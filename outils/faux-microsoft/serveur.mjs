// Un faux Microsoft sur cet ordinateur : la page d'accord, les jetons, IMAP et
// SMTP, avec des mails inventés. GreenMail garde les mails ; ce programme, devant
// lui, parle comme Outlook : XOAUTH2 seulement, chiffré, une copie de chaque
// envoi rangée par le serveur.
//
// Usage : node serveur.mjs <dossier> <greenmail.jar>, puis
// MAIL_MICROSOFT=<dossier> pour l'appli. Il faut java et openssl.
//
// Quatre adresses : moi@ et pro@ marchent, neuf@ ne peut pas envoyer (comme beaucoup de
// comptes récents), ferme@ a IMAP coupé. Le domaine est boite.example.
import { execFileSync, spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import http from "node:http";
import net from "node:net";
import path from "node:path";
import tls from "node:tls";

const folder = path.resolve(process.argv[2]);
const OAUTH = 4011;
const IMAP = 4013;
const SMTP = 4014;
const BEHIND = { imap: 3143, smtp: 3025 }; // GreenMail
const FOLDERS = ["Sent", "Drafts", "Deleted", "Junk", "Archive"]; // les noms d'Outlook
const OWN = ["Projets", "Projets/Atelier", "Factures", "Outbox", "Notes"]; // les siens, et deux d'Outlook, vides
mkdirSync(folder, { recursive: true });

const [key, certificate] = ["cle.pem", "certificat.pem"].map((name) => path.join(folder, name));
execFileSync("openssl", [
  "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "7", "-keyout", key, "-out", certificate,
  "-subj", "/CN=faux-microsoft", "-addext", "subjectAltName=DNS:localhost",
], { stdio: "ignore" });
const secure = { key: readFileSync(key), cert: readFileSync(certificate) };

const greenmail = spawn("java", [
  "-Dgreenmail.setup.test.smtp", "-Dgreenmail.setup.test.imap", "-Dgreenmail.hostname=127.0.0.1",
  "-Dgreenmail.auth.disabled", "-Dgreenmail.users.login=email", "-jar", path.resolve(process.argv[3]),
], { stdio: "ignore" });
greenmail.on("exit", () => process.exit(1));
for (const signal of ["SIGINT", "SIGTERM"]) process.on(signal, () => (greenmail.removeAllListeners("exit"), greenmail.kill(), process.exit()));

// ------------------------------------------------------------- l'accord --

const codes = new Map(); // code -> { adresse, retour }
const tokens = new Map(); // jeton -> adresse
const refreshes = new Map();
const read = async (stream) => {
  const parts = [];
  for await (const part of stream) parts.push(part);
  return Buffer.concat(parts).toString();
};
const grant = (address, scope) => {
  // Aussi longs que les vrais : le coffre de Windows les découpe.
  const [access, refresh] = [randomBytes(1300).toString("base64url"), randomBytes(900).toString("base64url")];
  tokens.set(access, address);
  refreshes.set(refresh, address);
  return { token_type: "Bearer", expires_in: 3600, scope, access_token: access, refresh_token: refresh };
};
http.createServer(async (request, response) => {
  const url = new URL(request.url, "http://localhost");
  if (url.pathname === "/authorize") {
    // La personne accepte aussitôt.
    const asked = url.searchParams;
    const wanted = ["offline_access", "https://outlook.office.com/IMAP.AccessAsUser.All", "https://outlook.office.com/SMTP.Send"];
    const back = new URL(asked.get("redirect_uri"));
    if (back.hostname !== "localhost" || !wanted.every((one) => asked.get("scope").split(" ").includes(one)))
      return response.writeHead(400).end("AADSTS50011");
    const code = randomBytes(9).toString("hex");
    codes.set(code, asked.get("login_hint"));
    back.searchParams.set("code", code);
    back.searchParams.set("state", asked.get("state"));
    return response.writeHead(302, { location: back.href }).end();
  }
  const asked = new URLSearchParams(await read(request));
  const from = asked.get("grant_type") === "refresh_token" ? refreshes.get(asked.get("refresh_token")) : codes.get(asked.get("code"));
  codes.delete(asked.get("code"));
  response.writeHead(from ? 200 : 400, { "content-type": "application/json" });
  response.end(JSON.stringify(from ? grant(from, asked.get("scope") ?? "") : { error: "invalid_grant", error_description: "AADSTS70000" }));
}).listen(OAUTH, "127.0.0.1");

/// L'adresse qu'un XOAUTH2 prouve, sinon rien.
const proven = (encoded) => {
  const [, user, token] = /^user=([^\x01]*)\x01auth=Bearer ([^\x01]*)\x01\x01$/.exec(Buffer.from(encoded, "base64")) ?? [];
  return user && tokens.get(token) === user ? user : undefined;
};

// Donne les lignes une à une, jusqu'à ce que `stop` rende le reste.
const lines = (socket, each) => {
  let rest = Buffer.alloc(0);
  const hear = (part) => {
    rest = Buffer.concat([rest, part]);
    for (let end; (end = rest.indexOf("\r\n")) >= 0 && socket.listeners("data").includes(hear);) {
      const line = rest.subarray(0, end).toString("latin1");
      rest = rest.subarray(end + 2);
      each(line);
    }
  };
  socket.on("data", hear);
  return () => (socket.off("data", hear), rest);
};
const joined = (one, other, rest) => {
  other.write(rest);
  one.pipe(other).pipe(one);
};
const quietly = (...sockets) => {
  for (const side of sockets) {
    side.on("error", () => sockets.forEach((socket) => socket.destroy()));
    side.on("close", () => sockets.forEach((socket) => socket.destroy()));
  }
};

// ----------------------------------------------------------------- IMAP --

/// Une boîte de GreenMail, ouverte. `ask` rend la réponse entière.
const mailbox = async (address) => {
  const socket = net.connect(BEHIND.imap, "127.0.0.1");
  let [text, wake] = ["", () => {}];
  const hear = (part) => ((text += part.toString("latin1")), wake());
  socket.on("data", hear).on("error", (error) => console.error(error));
  const until = async (pattern) => {
    while (!pattern.test(text)) await new Promise((done) => (wake = done));
    const said = text;
    text = "";
    return said;
  };
  await until(/^\* OK/);
  let count = 0;
  const ask = (command) => {
    const tag = `f${count++}`;
    socket.write(`${tag} ${command}\r\n`);
    return until(new RegExp(`^${tag} `, "m"));
  };
  const append = async (name, message, flags = "") => {
    socket.write(`f${count} APPEND ${name} (${flags}) {${message.length}}\r\n`);
    await until(/^\+/);
    socket.write(Buffer.concat([message, Buffer.from("\r\n")]));
    await until(new RegExp(`^f${count++} `, "m"));
  };
  await ask(`LOGIN "${address}" "x"`);
  return { socket, ask, append, leave: () => socket.off("data", hear) };
};

const CAPABILITY = "IMAP4 IMAP4rev1 AUTH=PLAIN AUTH=XOAUTH2 SASL-IR UIDPLUS MOVE ID UNSELECT CHILDREN IDLE NAMESPACE LITERAL+";
tls.createServer(secure, (socket) => {
  quietly(socket);
  const say = (text) => socket.write(`${text}\r\n`);
  say("* OK The Microsoft Exchange IMAP4 service is ready.");
  let waiting; // l'étiquette d'un AUTHENTICATE sans jeton
  const stop = lines(socket, async (line) => {
    const enter = async (tag, encoded) => {
      const address = proven(encoded);
      if (!address) return say(`${tag} NO AUTHENTICATE failed.`);
      if (address.startsWith("ferme@")) return say(`${tag} BAD User is authenticated but not connected.`);
      const rest = stop();
      const behind = await mailbox(address);
      quietly(socket, behind.socket);
      behind.leave();
      say(`${tag} OK AUTHENTICATE completed.`);
      joined(socket, behind.socket, rest);
    };
    if (waiting) {
      const tag = waiting;
      waiting = undefined;
      return enter(tag, line);
    }
    const [tag, command, ...rest] = line.split(" ");
    if (/^capability$/i.test(command)) return say(`* CAPABILITY ${CAPABILITY}`), say(`${tag} OK CAPABILITY completed.`);
    if (/^authenticate$/i.test(command) && /^xoauth2$/i.test(rest[0])) {
      if (rest[1]) return enter(tag, rest[1]);
      return (waiting = tag), say("+ ");
    }
    if (/^logout$/i.test(command)) return say("* BYE"), socket.end(`${tag} OK\r\n`);
    say(`${tag} BAD Command Error. 12`);
  });
}).listen(IMAP, "127.0.0.1");

// ----------------------------------------------------------------- SMTP --

/// Remet un mail à GreenMail et en range une copie dans les envoyés.
const deliver = async (address, recipients, message) => {
  const socket = net.connect(BEHIND.smtp, "127.0.0.1");
  const steps = ["HELO x", `MAIL FROM:<${address}>`, ...recipients.map((one) => `RCPT TO:<${one}>`), "DATA", message, "QUIT"];
  await new Promise((done, fail) => {
    socket.on("error", fail).on("close", done);
    lines(socket, (line) => {
      if (/^[45]/.test(line)) return fail(new Error(line));
      const step = steps.shift();
      if (step) socket.write(Buffer.isBuffer(step) ? step : `${step}\r\n`);
    });
  });
  const box = await mailbox(address);
  await box.append("Sent", message.subarray(0, -3), "\\Seen");
  box.socket.end();
};

const submission = (socket, ciphered) => {
  quietly(socket);
  const say = (text) => socket.write(`${text}\r\n`);
  let [address, waiting, recipients, data] = [undefined, false, [], undefined];
  const enter = (encoded) => {
    waiting = false;
    const user = proven(encoded);
    if (!user) return say("535 5.7.3 Authentication unsuccessful");
    if (user.startsWith("neuf@"))
      return say("535 5.7.139 Authentication unsuccessful, SmtpClientAuthentication is disabled for the Mailbox. Visit https://aka.ms/smtp_auth_disabled for more information.");
    address = user;
    say("235 2.7.0 Authentication successful");
  };
  const stop = lines(socket, (line) => {
    if (data) {
      data.push(line);
      if (line !== ".") return;
      const message = Buffer.from(`${data.join("\r\n")}\r\n`, "latin1");
      data = undefined;
      return deliver(address, recipients.splice(0), message).then(
        () => say("250 2.0.0 OK"),
        (error) => (console.error(error), say("554 5.2.0 STOREDRV.Submission.Exception")),
      );
    }
    if (waiting) return enter(line);
    const verb = line.split(" ")[0].toUpperCase();
    if (verb === "EHLO") return say(`250-faux-microsoft\r\n250-SIZE 157286400\r\n${ciphered ? "250-AUTH LOGIN XOAUTH2" : "250-STARTTLS"}\r\n250 8BITMIME`);
    if (verb === "STARTTLS") {
      stop();
      say("220 2.0.0 SMTP server ready");
      const inside = new tls.TLSSocket(socket, { isServer: true, ...secure });
      return submission(inside, true);
    }
    if (verb === "QUIT") return socket.end("221 2.0.0\r\n");
    if (/^AUTH XOAUTH2/i.test(line)) return line.split(" ")[2] ? enter(line.split(" ")[2]) : ((waiting = true), say("334 "));
    if (!address) return say("530 5.7.57 Client not authenticated to send mail.");
    if (verb === "RSET" || verb === "NOOP") return say("250 2.0.0 OK");
    if (verb === "MAIL") {
      if (!line.includes(`<${address}>`)) return say("554 5.2.252 SendAsDenied");
      return say("250 2.1.0 Sender OK");
    }
    if (verb === "RCPT") return recipients.push(/<([^>]+)>/.exec(line)[1]), say("250 2.1.5 Recipient OK");
    if (verb === "DATA") return (data = []), say("354 Start mail input; end with <CRLF>.<CRLF>");
    say("500 5.3.3 Unrecognized command");
  });
  if (!ciphered) say("220 faux-microsoft Microsoft ESMTP MAIL Service ready");
};
net.createServer((socket) => submission(socket, false)).listen(SMTP, "127.0.0.1");

// ----------------------------------------------------------- les boîtes --

const encoded = (text) => `=?utf-8?B?${Buffer.from(text).toString("base64")}?=`;
// Le dernier champ, s'il est là : son dossier.
const MAILS = [
  ["Vieux Club", "club@ancien.example", "Bien trop ancien", 200 * 24 * 60, "Plus de 90 jours."],
  ["Salomé Roux", "salome@atelier.example", "Photos de la table", 190, "Bonjour,\n\nVoici où en est la table : le plateau est poncé, il reste l'huile. Elle sera prête jeudi.\n\nSalomé"],
  ["Mairie de Valombre", "accueil@valombre.example", "Votre rendez-vous du 6 janvier", 1500, "Bonjour,\n\nVotre rendez-vous est confirmé le 6 janvier à 10 h, bureau 4. Pensez à un justificatif de domicile.\n\nLe service accueil"],
  ["Idris Benali", "idris@equipe.example", "Compte rendu de lundi", 2900, "Salut,\n\nLe compte rendu est prêt. Trois points restent ouverts : les délais, la livraison et le devis.\n\nIdris"],
  ["Coopérative du Pré", "panier@dupre.example", "Le panier de la semaine", 4400, "Au menu : poireaux, courges, pommes et un pot de miel. Retrait vendredi dès 17 h."],
  ["Scierie Morel", "commandes@morel.example", "Planches de chêne : livraison", 6200, "Bonjour,\n\nVos planches partent lundi. Comptez trois jours.\n\nScierie Morel", "Projets/Atelier"],
  ["Énergie Ouest", "clients@ouest.example", "Facture de décembre", 8000, "Votre facture de décembre est de 61 €.", "Factures"],
];
const fill = async (address) => {
  const box = await mailbox(address);
  for (const name of [...FOLDERS, ...OWN]) await box.ask(`CREATE ${name}`);
  for (const [name, from, subject, ago, text, folder = "INBOX"] of MAILS.toReversed()) {
    const date = new Date(Date.now() - ago * 60_000).toUTCString().replace("GMT", "+0000");
    const message = [
      `From: ${encoded(name)} <${from}>`, `To: ${address}`, `Subject: ${encoded(subject)}`, `Date: ${date}`,
      `Message-ID: <${ago}@${from.split("@")[1]}>`, "MIME-Version: 1.0", "Content-Type: text/plain; charset=utf-8",
      "Content-Transfer-Encoding: base64", "", Buffer.from(text).toString("base64"),
    ].join("\r\n");
    await box.append(folder, Buffer.from(message));
  }
  box.socket.end();
};
const ready = (port) =>
  new Promise((done) => {
    const socket = net.connect(port, "127.0.0.1", () => (socket.destroy(), done()));
    socket.on("error", () => setTimeout(() => ready(port).then(done), 200));
  });
await Promise.all(Object.values(BEHIND).map(ready));
for (const user of ["moi", "pro", "neuf"]) await fill(`${user}@boite.example`);

writeFileSync(path.join(folder, "microsoft.toml"), `client-id = "essai"
endpoints.authorization = "http://127.0.0.1:${OAUTH}/authorize"
endpoints.token = "http://127.0.0.1:${OAUTH}/token"
endpoints.redirection = "http://localhost"
`);
const trusted = JSON.stringify(certificate);
writeFileSync(path.join(folder, "reseau.toml"), `imap.server = "imaps://localhost:${IMAP}"
imap.tls.cert = ${trusted}
smtp.server = "smtp://localhost:${SMTP}"
smtp.starttls = true
smtp.tls.cert = ${trusted}
`);
console.log("Faux Microsoft prêt");
