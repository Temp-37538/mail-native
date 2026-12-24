// Un faux Google sur cet ordinateur : la page d'accord, les jetons et Gmail,
// avec des mails inventés. L'appli et les programmes de Pimalaya l'utilisent
// comme le vrai, à travers un proxy et un certificat à lui.
//
// Usage : node serveur.mjs <dossier>, puis MAIL_GOOGLE=<dossier> pour l'appli.
// Le dossier reçoit certificat, clé et réglages. openssl est nécessaire.
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import http from "node:http";
import https from "node:https";
import path from "node:path";
import { createEmulator } from "emulate";

const folder = path.resolve(process.argv[2]);
const MAILS = 4002; // le Gmail d'emulate
const FRONT = 4003; // le nôtre, devant
const HOSTS = 4004; // « gmail.googleapis.com » et « www.googleapis.com »
const PROXY = 4005;
const me = "moi@boite.example";
const client = { id: "essai.apps.googleusercontent.com", secret: "essai" };
mkdirSync(folder, { recursive: true });

const encoded = (text) => `=?utf-8?B?${Buffer.from(text).toString("base64")}?=`;
const mail = (id, name, address, subject, ago, labels, body) => {
  const date = new Date(Date.now() - ago * 60_000);
  const text = [
    `From: ${encoded(name)} <${address}>`, `To: ${me}`, `Subject: ${encoded(subject)}`,
    `Date: ${date.toUTCString().replace("GMT", "+0000")}`, `Message-ID: <${id}@boite.example>`, "MIME-Version: 1.0", body,
  ].join("\r\n");
  return {
    id, from: address, to: me, subject, user_email: me, date: date.toISOString(), label_ids: labels,
    raw: Buffer.from(text).toString("base64url"),
  };
};
const part = (type, text) => `Content-Type: ${type}; charset=utf-8\r\n\r\n${text}`;
const plain = (text) => part("text/plain", text);
const attached = (text, name) =>
  `Content-Type: multipart/mixed; boundary=coupe\r\n\r\n--coupe\r\n${plain(text)}\r\n--coupe\r\n` +
  `Content-Type: application/pdf; name="${name}"\r\nContent-Disposition: attachment; filename="${name}"\r\n` +
  `Content-Transfer-Encoding: base64\r\n\r\nSW52ZW50w6k=\r\n--coupe--\r\n`;
const seed = {
  google: {
    users: [{ email: me, name: "Moi" }],
    messages: [
      mail("m1", "Nora Petit", "nora@voisins.example", "Clés du local", 4300, ["INBOX", "UNREAD"], plain("Bonsoir,\n\nJ'ai laissé les clés du local chez le gardien. Tu peux passer les prendre avant 20 h.\n\nNora")),
      mail("m2", "Banque Orée", "releves@oree.example", "Votre relevé de décembre est disponible", 1500, ["INBOX", "UNREAD"], part("text/html", "<h1>Votre relevé</h1><p>Bonjour,</p><p>Votre relevé du mois de <b>décembre</b> est disponible.</p><p>Banque Orée</p>")),
      mail("m3", "École Al-Bayane", "cours@al-bayane.example", "Cours d'arabe : leçon 4", 290, ["INBOX", "STARRED"], plain("As-salâmu ʿalaykum,\n\nLa leçon 4 porte sur la phrase nominale. À préparer pour la prochaine fois :\n\nالكتابُ جديدٌ\nالبيتُ كبيرٌ\n\nLe cours commence à 18 h 30.")),
      mail("m4", "Karim Belhadj", "karim@amis.example", "Samedi matin ?", 95, ["INBOX", "UNREAD"], plain("Salut,\n\nJe passe dans ton coin samedi matin. On se retrouve vers 10 h ?\n\nKarim")),
      mail("m5", "Léa Fontanel", "lea@studio.example", "Plans du salon, version 3", 12, ["INBOX", "UNREAD"], attached("Bonjour,\n\nVoici la troisième version des plans. J'ai tenu compte de tes remarques sur la fenêtre et la bibliothèque.\n\nDis-moi si on peut lancer le devis.\n\nLéa", "plans-v3.pdf")),
      mail("m6", "Loterie", "gains@loterie.example", "Vous avez gagné", 600, ["SPAM", "UNREAD"], plain("Cliquez ici.")),
    ],
  },
};
await createEmulator({ service: "google", port: MAILS, seed });
const mails = `http://127.0.0.1:${MAILS}`;

const read = async (request) => {
  const parts = [];
  for await (const part of request) parts.push(part);
  return Buffer.concat(parts);
};

const pass = async (method, url, headers, body) => {
  const kept = Object.fromEntries(
    Object.entries(headers).filter(([name]) => ["authorization", "content-type"].includes(name.toLowerCase())),
  );
  const answer = await fetch(mails + url.replace("format=RAW", "format=raw"), {
    method, headers: kept, redirect: "manual", body: ["GET", "HEAD"].includes(method) ? undefined : body,
  });
  return { status: answer.status, headers: answer.headers, body: Buffer.from(await answer.arrayBuffer()) };
};

// Plusieurs lectures en une requête : emulate ne connaît pas.
const batch = async (request, body) => {
  const boundary = /boundary="?([^";]+)/.exec(request.headers["content-type"])[1];
  const answers = [];
  for (const read of body.toString("utf8").split(`--${boundary}`).slice(1, -1)) {
    const [outer, inner] = read.replace(/^\r\n/, "").split(/\r\n\r\n([^]*)/);
    const id = /content-id:\s*<?([^>\r\n]+)/i.exec(outer)?.[1] ?? "";
    const [method, url] = inner.split(" ");
    const answer = await pass(method, url, request.headers);
    answers.push(
      `--answers\r\nContent-Type: application/http\r\nContent-ID: <response-${id}>\r\n\r\n` +
        `HTTP/1.1 ${answer.status} OK\r\nContent-Type: application/json; charset=UTF-8\r\n` +
        `Content-Length: ${answer.body.length}\r\n\r\n${answer.body}\r\n`,
    );
  }
  return `${answers.join("")}--answers--\r\n`;
};

// Gmail ne garde qu'un exemplaire d'un mail : importé de nouveau, il répond
// celui qu'il a déjà, corbeille comprise.
const known = async (request, body) => {
  const id = (raw) => /^message-id:\s*(\S+)/im.exec(Buffer.from(raw ?? "", "base64url").toString("latin1"))?.[1];
  const wanted = id(JSON.parse(body).raw);
  const at = "/gmail/v1/users/me/messages";
  const { messages = [] } = JSON.parse((await pass("GET", `${at}?includeSpamTrash=true&maxResults=500`, request.headers)).body);
  for (const message of messages) {
    const answer = await pass("GET", `${at}/${message.id}?format=raw`, request.headers);
    if (wanted && id(JSON.parse(answer.body).raw) === wanted) return answer;
  }
};

// Un mail envoyé à soi-même arrive, comme avec Gmail.
const deliver = async ({ id }, request) => {
  const at = `/gmail/v1/users/me/messages/${id}`;
  const { payload } = JSON.parse((await pass("GET", `${at}?format=metadata`, request.headers)).body);
  if (!payload.headers.some(({ name, value }) => name === "To" && value.includes(me))) return;
  const headers = { ...request.headers, "content-type": "application/json" };
  await pass("POST", `${at}/modify`, headers, JSON.stringify({ addLabelIds: ["INBOX", "UNREAD"] }));
};

const handle = async (request, response) => {
  const url = new URL(request.url, "http://localhost");
  const body = await read(request);
  if (process.env.BAVARD) console.log(request.method, request.url);
  if (url.pathname === "/o/oauth2/v2/auth") {
    // La personne accepte aussitôt.
    const answer = await pass("POST", "/o/oauth2/v2/auth/callback",
      { "content-type": "application/x-www-form-urlencoded" }, new URLSearchParams([...url.searchParams, ["email", me]]).toString());
    response.writeHead(302, { location: answer.headers.get("location") }).end();
  } else if (url.pathname.endsWith("/profile")) {
    // Lui non plus. La position dans l'historique, prise de l'historique.
    const history = await pass("GET", "/gmail/v1/users/me/history?startHistoryId=1", request.headers);
    if (history.status !== 200) return response.writeHead(history.status, { "content-type": "application/json" }).end(history.body);
    const { historyId } = JSON.parse(history.body);
    response.writeHead(200, { "content-type": "application/json" });
    response.end(JSON.stringify({ emailAddress: me, messagesTotal: 0, threadsTotal: 0, historyId }));
  } else if (url.pathname.startsWith("/batch/")) {
    response.writeHead(200, { "content-type": "multipart/mixed; boundary=answers" }).end(await batch(request, body));
  } else {
    const copy = url.pathname.endsWith("/messages/import") ? await known(request, body) : undefined;
    const answer = copy ?? (await pass(request.method, request.url, request.headers, body));
    if (url.pathname.endsWith("/messages/send") && answer.status === 200) await deliver(JSON.parse(answer.body), request);
    response.writeHead(answer.status, {
      "content-type": answer.headers.get("content-type") ?? "application/json", "content-length": answer.body.length,
    }).end(answer.body);
  }
};
const safely = (request, response) =>
  handle(request, response).catch((error) => {
    console.error(request.method, request.url, error);
    response.writeHead(500).end();
  });

const [key, certificate] = ["cle.pem", "certificat.pem"].map((name) => path.join(folder, name));
execFileSync("openssl", [
  "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "7", "-keyout", key, "-out", certificate,
  "-subj", "/CN=faux-google",
  "-addext", "subjectAltName=DNS:gmail.googleapis.com,DNS:www.googleapis.com",
], { stdio: "ignore" });

http.createServer(safely).listen(FRONT, "127.0.0.1");
https.createServer({ key: readFileSync(key), cert: readFileSync(certificate) }, safely).listen(HOSTS, "127.0.0.1");
// Toute adresse demandée au proxy mène ici : rien ne sort de l'ordinateur.
const { connect } = await import("node:net");
http.createServer().on("connect", (_, socket, head) => {
  const inside = connect(HOSTS, "127.0.0.1", () => {
    socket.write("HTTP/1.1 200 Connection Established\r\n\r\n");
    inside.write(head);
    inside.pipe(socket).pipe(inside);
  });
  for (const side of [inside, socket]) side.on("error", () => (inside.destroy(), socket.destroy()));
}).listen(PROXY, "127.0.0.1");

const front = `http://127.0.0.1:${FRONT}`;
writeFileSync(path.join(folder, "google.toml"), `client-id = "${client.id}"
client-secret.raw = "${client.secret}"
endpoints.authorization = "${front}/o/oauth2/v2/auth"
endpoints.token = "${front}/oauth2/token"
endpoints.revocation = "${front}/oauth2/revoke"
`);
writeFileSync(path.join(folder, "reseau.toml"), `gmail.tls.cert = ${JSON.stringify(certificate)}
gmail.proxy.url = "http://127.0.0.1:${PROXY}"
`);
console.log("Faux Google prêt");
