// Un faux Gmail sur cet ordinateur : IMAP et SMTP avec un mot de passe
// d'application, et des mails inventés. Aucun vrai compte, rien à installer.
//
// Il imite ce que Gmail a de particulier. Un mail n'y existe qu'une fois, et ses
// dossiers sont des libellés. Effacé de la corbeille ou des indésirables, il est
// perdu pour de bon ; effacé d'ailleurs, il perd seulement ce libellé. Un envoi
// se range tout seul. Les dossiers ont leurs noms français, codés comme par IMAP.
//
// Usage : node serveur.mjs <dossier>, puis MAIL_GOOGLE=<dossier> pour l'appli.
// Adresse moi@boite.example, mot de passe « abcd efgh ijkl mnop ». Il faut
// openssl. BAVARD=1 montre les commandes reçues. BEAUCOUP=50000 ajoute autant
// de vieux mails, un toutes les 105 minutes (50 000 font dix ans). ECHANGES=1
// ajoute deux conversations, dont une piégée. PORT change le port de l'IMAP,
// celui du SMTP le suit.
import { execFileSync } from "node:child_process";
import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import net from "node:net";
import path from "node:path";
import tls from "node:tls";
import { crc32, deflateSync } from "node:zlib";

const folder = path.resolve(process.argv[2]);
const IMAP = Number(process.env.PORT ?? 4021);
const SMTP = IMAP + 1;
const ME = "moi@boite.example";
const PASSWORD = "abcdefghijklmnop";
mkdirSync(folder, { recursive: true });

// ----------------------------------------------------------- les libellés --

const TRASH = "[Gmail]/Corbeille";
const SPAM = "[Gmail]/Spam";
const SENT = "[Gmail]/Messages envoy&AOk-s";
const ALL = "[Gmail]/Tous les messages";
const STARRED = "[Gmail]/Suivis";
const uses = new Map([
  ["INBOX", ""], ["Famille", ""], ["Maison", ""], ["Maison/Re&AOc-us", ""], ["Projets/2026", ""], [ALL, "\\All"], [SENT, "\\Sent"], ["[Gmail]/Brouillons", "\\Drafts"],
  [SPAM, "\\Junk"], [TRASH, "\\Trash"], ["[Gmail]/Important", "\\Important"], [STARRED, "\\Flagged"],
]);

/// { raw, id, date, labels: Set, flags: Set, uids: Map(dossier -> uid) }
let mails = [];
const next = new Map(); // dossier -> prochain uid
const lists = new Map(); // dossier -> ses mails dans l'ordre, et la place de chacun
let changes = 1;
const highest = new Map(); // dossier -> son dernier changement (HIGHESTMODSEQ)
const ears = new Set(); // ceux qui attendent (IDLE) : { dossier, dire }
/// Prévient ceux qui attendent dans un dossier, une fois le mail rangé.
const ring = (names) => {
  for (const ear of ears) if (names.has(ear.name)) setImmediate(() => ears.has(ear) && ear.tell());
};

/// Les dossiers où un mail se voit.
const places = ({ labels, flags }) => {
  const apart = [TRASH, SPAM].filter((name) => labels.has(name));
  if (apart.length) return apart;
  return [...labels, ALL, ...(flags.has("\\Flagged") ? [STARRED] : [])];
};
/// Un changement se voit dans les dossiers où le mail était, et où il est.
const settle = (mail) => {
  const now = new Set(places(mail));
  changes++;
  const touched = new Set([...mail.uids.keys(), ...now]);
  for (const name of touched) highest.set(name, changes);
  ring(touched);
  for (const name of mail.uids.keys()) if (!now.has(name)) (mail.uids.delete(name), lists.delete(name));
  for (const name of now) {
    if (mail.uids.has(name)) continue;
    const uid = next.get(name) ?? 1;
    mail.uids.set(name, uid);
    lists.delete(name);
    next.set(name, uid + 1);
  }
};
const header = (raw, name) =>
  new RegExp(`^${name}:[ \\t]*((?:.*(?:\\r\\n[ \\t])?)*)`, "im").exec(raw.toString("latin1", 0, (raw.indexOf("\r\n\r\n") + 1 || raw.length + 1) - 1))?.[1].trim();
const ordered = (name) => {
  if (!lists.has(name)) {
    const all = mails.filter((mail) => mail.uids.has(name)).sort((a, b) => a.uids.get(name) - b.uids.get(name));
    lists.set(name, { all, at: new Map(all.map((mail, at) => [mail, at + 1])) });
  }
  return lists.get(name);
};
const ids = new Map(); // Message-ID -> mail
/// Range un mail. Celui que Gmail a déjà reste le même, corbeille comprise.
const store = (raw, labels, flags) => {
  const id = header(raw, "Message-ID");
  let mail = id && ids.get(id);
  if (mail && !mails.includes(mail)) mail = undefined;
  if (mail) for (const label of labels) mail.labels.add(label);
  else mails.push((mail = { raw, id, date: new Date(header(raw, "Date")), labels: new Set(labels), flags: new Set(flags), uids: new Map() }));
  if (id) ids.set(id, mail);
  settle(mail);
  return mail;
};
const put = (mail, to) => {
  if (to === STARRED) mail.flags.add("\\Flagged");
  else if (to === TRASH || to === SPAM) mail.labels.delete("INBOX"), mail.labels.add(to);
  else if (to !== ALL) mail.labels.add(to);
};
const erase = (mail, from) => {
  if (from === TRASH || from === SPAM) {
    mails = mails.filter((other) => other !== mail);
    console.log(`Perdu pour de bon : ${mail.id}`);
    mail.labels.clear();
    changes++;
    for (const name of mail.uids.keys()) (lists.delete(name), highest.set(name, changes));
    ring(new Set(mail.uids.keys()));
    return mail.uids.clear();
  }
  // Rien n'enlève un mail des envoyés ni de « Tous les messages ».
  if (from === STARRED) mail.flags.delete("\\Flagged");
  else if (from !== SENT && from !== ALL) mail.labels.delete(from);
  settle(mail);
};
const move = (mail, from, to) => {
  put(mail, to);
  if (from === TRASH || from === SPAM) mail.labels.delete(from);
  else if (from !== to && from !== SENT) mail.labels.delete(from);
  settle(mail);
};

// ----------------------------------------------------------------- lignes --

/// Les commandes une à une, avec leurs littéraux ; `raw` rend le reste.
const listen = (socket, each, more = () => {}) => {
  let [rest, command, wanted] = [Buffer.alloc(0), [], 0];
  const hear = (part) => {
    rest = Buffer.concat([rest, part]);
    for (;;) {
      if (wanted) {
        if (rest.length < wanted) return;
        command.push(rest.subarray(0, wanted));
        [rest, wanted] = [rest.subarray(wanted), 0];
      }
      const end = rest.indexOf("\r\n");
      if (end < 0) return;
      const line = rest.subarray(0, end).toString("latin1");
      rest = rest.subarray(end + 2);
      const literal = more && /\{(\d+)(\+?)\}$/.exec(line);
      command.push(literal ? line.slice(0, literal.index) : line);
      if (literal) {
        wanted = Number(literal[1]);
        if (!literal[2]) more();
        if (wanted) continue;
        command.push(Buffer.alloc(0));
        continue;
      }
      const whole = command;
      command = [];
      each(whole);
    }
  };
  socket.on("data", hear).on("error", () => socket.destroy());
};
/// Les mots d'une commande : atomes, textes, littéraux, listes.
const words = (parts) => {
  const lists = [[]];
  for (const part of parts) {
    if (Buffer.isBuffer(part)) {
      lists.at(-1).push(part);
      continue;
    }
    for (const [, open, close, text, atom] of part.matchAll(/(\()|(\))|"((?:[^"\\]|\\.)*)"|((?:[^\s()"[]|\[[^\]]*\])+)/g)) {
      if (open) lists.push([]);
      else if (close) lists.at(-2).push(lists.pop());
      else lists.at(-1).push(atom ?? text.replace(/\\(.)/g, "$1"));
    }
  }
  return lists[0];
};
const known = (address, password) => address.toLowerCase() === ME && password === PASSWORD;
const plain = (encoded) => Buffer.from(encoded, "base64").toString().split("\0").slice(1);

// ------------------------------------------------------------------- IMAP --

const CAPABILITY =
  "IMAP4rev1 UNSELECT IDLE NAMESPACE QUOTA ID XLIST CHILDREN X-GM-EXT-1 UIDPLUS ENABLE MOVE CONDSTORE ESEARCH UTF8=ACCEPT LIST-EXTENDED LIST-STATUS LITERAL- SPECIAL-USE APPENDLIMIT=35651584";
const quoted = (name) => `"${name.replace(/["\\]/g, "\\$&")}"`;

const imap = (socket) => {
  let [entered, selected, waiting, ear] = [false, undefined, undefined, undefined];
  socket.on("close", () => ears.delete(ear));
  const say = (text) => socket.write(`${text}\r\n`);
  const listed = () => ordered(selected).all;
  const among = (set) => {
    const all = listed();
    const uid = (mail) => mail.uids.get(selected);
    const top = all.length ? uid(all.at(-1)) : 0;
    // Le premier mail à partir de ce numéro : ils sont dans l'ordre.
    const from = (wanted) => {
      let [low, high] = [0, all.length];
      while (low < high) {
        const middle = (low + high) >> 1;
        if (uid(all[middle]) < wanted) low = middle + 1;
        else high = middle;
      }
      return low;
    };
    const chosen = new Set();
    for (const range of set.split(",")) {
      const [one, other = one] = range.split(":").map((end) => (end === "*" ? top : Number(end)));
      for (let at = from(Math.min(one, other)); at < all.length && uid(all[at]) <= Math.max(one, other); at++) chosen.add(all[at]);
    }
    return [...chosen].sort((a, b) => uid(a) - uid(b));
  };
  let asked = {}; // la dernière recherche par numéros, la même pour chaque mail
  const isAmong = (set, mail) => {
    if (asked.set !== set || asked.all !== listed()) asked = { set, all: listed(), mails: new Set(among(set)) };
    return asked.mails.has(mail);
  };
  const matches = (mail, keys) => {
    const text = (value) => value.toString().toLowerCase();
    const day = (value) => new Date(`${value} UTC`);
    const one = () => {
      const key = keys.shift();
      if (Array.isArray(key)) return matches(mail, [...key]);
      switch (key.toUpperCase()) {
        case "ALL": return true;
        case "NOT": return !one();
        case "OR": { const [a, b] = [one(), one()]; return a || b; }
        case "UID": return isAmong(keys.shift(), mail);
        case "SENTSINCE": case "SINCE": return mail.date >= day(keys.shift());
        case "SENTBEFORE": case "BEFORE": return mail.date < day(keys.shift());
        case "HEADER": {
          const value = header(mail.raw, keys.shift());
          return value !== undefined && value.toLowerCase().includes(text(keys.shift()));
        }
        default: throw new Error(`SEARCH ${key}`);
      }
    };
    let all = true;
    while (keys.length) all = one() && all;
    return all;
  };
  const fetched = (mail, asked) => {
    const parts = [Buffer.from(`UID ${mail.uids.get(selected)}`)];
    for (const item of asked.flat()) {
      const body = /^BODY(\.PEEK)?\[(.*)\]$/i.exec(item);
      if (/^uid$/i.test(item)) continue;
      if (/^flags$/i.test(item)) parts.push(Buffer.from(`FLAGS (${[...mail.flags].join(" ")})`));
      else if (/^rfc822\.size$/i.test(item)) parts.push(Buffer.from(`RFC822.SIZE ${mail.raw.length}`));
      else if (body) {
        const fields = /^HEADER\.FIELDS \((.*)\)$/i.exec(body[2])?.[1].split(" ").map((name) => name.replaceAll('"', ""));
        const found = fields?.map((name) => [name, header(mail.raw, name)]).filter(([, value]) => value !== undefined);
        const text = found ? Buffer.from(`${found.map(([name, value]) => `${name}: ${value}\r\n`).join("")}\r\n`, "latin1") : mail.raw;
        parts.push(Buffer.concat([Buffer.from(`BODY[${body[2]}] {${text.length}}\r\n`), text]));
      } else throw new Error(`FETCH ${item}`);
    }
    const number = (ordered(selected).at.get(mail) ?? 0);
    socket.write(Buffer.concat([Buffer.from(`* ${number} FETCH (`), ...parts.flatMap((part, at) => (at ? [Buffer.from(" "), part] : [part])), Buffer.from(")\r\n")]));
  };
  const gone = (chosen, act) => {
    for (const mail of chosen) {
      const number = (ordered(selected).at.get(mail) ?? 0);
      act(mail);
      if (!mail.uids.has(selected)) say(`* ${number} EXPUNGE`);
    }
  };
  /// Copie ou déplace, et dit les nouveaux numéros.
  const carry = (tag, verb, chosen, to, act) => {
    if (!uses.has(to)) return say(`${tag} NO [TRYCREATE] No folder ${to} (Failure)`);
    const before = chosen.map((mail) => mail.uids.get(selected));
    const from = selected;
    const lines = [];
    for (const mail of chosen) {
      const number = (ordered(selected).at.get(mail) ?? 0);
      act(mail);
      if (!mail.uids.has(from)) lines.push(`* ${number} EXPUNGE`);
    }
    const code = chosen.length ? `[COPYUID 1 ${before.join(",")} ${chosen.map((mail) => mail.uids.get(to) ?? 1).join(",")}] ` : "";
    if (verb === "MOVE" && code) say(`* OK ${code}`);
    lines.forEach(say);
    say(`${tag} OK ${verb === "COPY" ? code : ""}(Success)`);
  };
  const enter = (tag, address, password) => {
    if (!known(address, password)) {
      // Le vrai mot de passe du compte, comme tout ce qui n'a pas seize lettres.
      return say(/^[a-z]{16}$/.test(password)
        ? `${tag} NO [AUTHENTICATIONFAILED] Invalid credentials (Failure)`
        : `${tag} NO [ALERT] Application-specific password required: https://support.google.com/accounts/answer/185833 (Failure)`);
    }
    entered = true;
    say(`* CAPABILITY ${CAPABILITY}`);
    say(`${tag} OK ${ME} authenticated (Success)`);
  };
  const run = (tag, verb, rest) => {
    switch (verb) {
      case "CAPABILITY": return say(`* CAPABILITY ${entered ? CAPABILITY : "IMAP4rev1 UNSELECT IDLE NAMESPACE QUOTA ID XLIST CHILDREN X-GM-EXT-1 XYZZY SASL-IR AUTH=XOAUTH2 AUTH=PLAIN AUTH=PLAIN-CLIENTTOKEN AUTH=OAUTHBEARER"}`), say(`${tag} OK Thats all she wrote!`);
      case "NOOP": return say(`${tag} OK Success`);
      case "ID": return say("* ID NIL"), say(`${tag} OK Success`);
      case "LOGOUT": return say("* BYE LOGOUT Requested"), socket.end(`${tag} OK 73 good day (Success)\r\n`);
      case "LOGIN": return enter(tag, String(rest[0]), String(rest[1]));
      case "AUTHENTICATE":
        if (rest[0].toUpperCase() !== "PLAIN") return say(`${tag} NO Unsupported`);
        if (rest[1]) return enter(tag, ...plain(rest[1]));
        return (waiting = tag), say("+ ");
    }
    if (!entered) return say(`${tag} BAD Unknown command`);
    const name = String(rest[0] ?? "").replace(/^inbox$/i, "INBOX");
    switch (verb) {
      case "ENABLE": return say("* ENABLED"), say(`${tag} OK Success`);
      case "IDLE":
        if (!selected) return say(`${tag} BAD IDLE not allowed now.`);
        ear = { tag, name: selected, tell: () => say(`* ${listed().length} EXISTS`) };
        return ears.add(ear), say("+ idling");
      case "LIST": {
        const shape = new RegExp(`^${String(rest[1]).replace(/[.[\]\\+?^$()|]/g, "\\$&").replace(/[*%]/g, ".*")}$`);
        say('* LIST (\\HasChildren \\Noselect) "/" "[Gmail]"');
        // LIST-STATUS : ce que les dossiers contiennent, dans la même réponse.
        const [, , after, [status, items] = []] = rest;
        const told = /^return$/i.test(after) && /^status$/i.test(status) ? items : undefined;
        for (const [name, use] of uses) {
          if (!shape.test(name)) continue;
          say(`* LIST (\\HasNoChildren${use && ` ${use}`}) "/" ${quoted(name)}`);
          const values = { MESSAGES: () => ordered(name).all.length, UIDNEXT: () => next.get(name) ?? 1, UIDVALIDITY: () => 1, HIGHESTMODSEQ: () => highest.get(name) ?? 1 };
          if (told) say(`* STATUS ${quoted(name)} (${told.map((item) => `${item} ${values[item]()}`).join(" ")})`);
        }
        return say(`${tag} OK Success`);
      }
      case "CREATE":
        if (uses.has(name)) return say(`${tag} NO [ALREADYEXISTS] Duplicate folder name ${name} (Failure)`);
        return uses.set(name, ""), say(`${tag} OK Success`);
      case "DELETE":
        // Le libellé part, ses mails restent.
        if (uses.get(name) !== "" || name === "INBOX") return say(`${tag} NO [CANNOT] ${name} (Failure)`);
        for (const mail of mails) (mail.labels.delete(name), settle(mail));
        return uses.delete(name), say(`${tag} OK Success`);
      case "SELECT": case "EXAMINE":
        if (!uses.has(name)) return say(`${tag} NO [NONEXISTENT] Unknown Mailbox: ${name} (Failure)`);
        selected = name;
        say("* FLAGS (\\Answered \\Flagged \\Draft \\Deleted \\Seen $NotPhishing $Phishing)");
        say("* OK [PERMANENTFLAGS (\\Answered \\Flagged \\Draft \\Deleted \\Seen $NotPhishing $Phishing \\*)] Flags permitted.");
        say("* OK [UIDVALIDITY 1] UIDs valid.");
        say(`* ${listed().length} EXISTS`);
        say("* 0 RECENT");
        say(`* OK [UIDNEXT ${next.get(name) ?? 1}] Predicted next UID.`);
        say(`* OK [HIGHESTMODSEQ ${highest.get(name) ?? 1}]`);
        return say(`${tag} OK [READ-WRITE] ${name} selected. (Success)`);
      case "APPEND": {
        if (!uses.has(name)) return say(`${tag} NO [TRYCREATE] No folder ${name} (Failure)`);
        const mail = store(rest.at(-1), [name], rest.slice(1, -1).find(Array.isArray) ?? []);
        return say(`${tag} OK [APPENDUID 1 ${mail.uids.get(name) ?? 1}] (Success)`);
      }
      case "UID": {
        const [asked, ...more] = rest;
        switch (asked.toUpperCase()) {
          case "SEARCH": {
            const uids = listed().filter((mail) => matches(mail, [...more])).map((mail) => mail.uids.get(selected));
            return say(["* SEARCH", ...uids].join(" ")), say(`${tag} OK SEARCH completed (Success)`);
          }
          case "FETCH": return among(more[0]).forEach((mail) => fetched(mail, more.slice(1))), say(`${tag} OK Success`);
          case "STORE": {
            const [set, how, flags] = more;
            for (const mail of among(set)) {
              for (const flag of [flags].flat()) how.startsWith("-") ? mail.flags.delete(flag) : mail.flags.add(flag);
              if (!/silent/i.test(how)) fetched(mail, ["FLAGS"]);
              settle(mail);
            }
            return say(`${tag} OK Success`);
          }
          case "COPY": return carry(tag, "COPY", among(more[0]), String(more[1]), (mail) => (put(mail, String(more[1])), settle(mail)));
          case "MOVE": { const from = selected; return carry(tag, "MOVE", among(more[0]), String(more[1]), (mail) => move(mail, from, String(more[1]))); }
          case "EXPUNGE":
            gone(among(more[0]).filter((mail) => mail.flags.has("\\Deleted")), (mail) => (mail.flags.delete("\\Deleted"), erase(mail, selected)));
            return say(`${tag} OK Success`);
        }
      }
    }
    throw new Error(verb);
  };
  say("* OK Gimap ready for requests from 127.0.0.1");
  listen(socket, (parts) => {
    if (waiting) {
      const tag = waiting;
      waiting = undefined;
      return enter(tag, ...plain(parts[0]));
    }
    if (ear) {
      const { tag } = ear;
      ears.delete(ear);
      ear = undefined;
      return say(/^done$/i.test(parts[0]) ? `${tag} OK IDLE terminated (Success)` : `${tag} BAD Expected DONE`);
    }
    const [tag, verb = "", ...rest] = words(parts);
    const secret = /^(login|authenticate)$/i.test(verb);
    if (process.env.BAVARD) console.log("IMAP", selected ?? "-", secret ? `${tag} ${verb}` : parts.map((part) => (Buffer.isBuffer(part) ? `{${part.length}}` : part)).join(""));
    try {
      run(tag, verb.toUpperCase(), rest);
    } catch (error) {
      console.error("Pas compris :", error);
      say(`${tag} BAD Could not parse command`);
    }
  }, () => say("+ go ahead"));
};

// ------------------------------------------------------------------- SMTP --

const smtp = (socket) => {
  const say = (text) => socket.write(`${text}\r\n`);
  let [entered, waiting, recipients, data] = [false, false, [], undefined];
  const enter = ([address, password]) => {
    waiting = false;
    entered = known(address, password);
    say(entered ? "235 2.7.0 Accepted" : "535-5.7.8 Username and Password not accepted. For more information, go to\r\n535 5.7.8  https://support.google.com/mail/?p=BadCredentials - gsmtp");
  };
  say("220 smtp.gmail.com ESMTP - gsmtp");
  listen(socket, ([line]) => {
    if (data) {
      if (line !== ".") return data.push(line.replace(/^\.\./, "."));
      const raw = Buffer.from(`${data.join("\r\n")}\r\n`, "latin1");
      data = undefined;
      // À soi-même : le même mail, dans les deux dossiers.
      const back = recipients.splice(0).some((one) => one.toLowerCase() === ME);
      store(raw, back ? [SENT, "INBOX"] : [SENT], back ? [] : ["\\Seen"]);
      return say("250 2.0.0 OK - gsmtp");
    }
    if (waiting) return enter(plain(line));
    const verb = line.split(" ")[0].toUpperCase();
    if (process.env.BAVARD) console.log("SMTP", verb);
    if (verb === "EHLO") return say("250-smtp.gmail.com at your service\r\n250-SIZE 35882577\r\n250-8BITMIME\r\n250-AUTH LOGIN PLAIN XOAUTH2 PLAIN-CLIENTTOKEN OAUTHBEARER XOAUTH\r\n250-ENHANCEDSTATUSCODES\r\n250-PIPELINING\r\n250 SMTPUTF8");
    if (verb === "QUIT") return socket.end("221 2.0.0 closing connection - gsmtp\r\n");
    if (/^AUTH PLAIN/i.test(line)) return line.split(" ")[2] ? enter(plain(line.split(" ")[2])) : ((waiting = true), say("334 "));
    if (!entered) return say("530-5.7.0 Authentication Required. - gsmtp");
    if (["RSET", "NOOP", "MAIL"].includes(verb)) return say("250 2.1.0 OK - gsmtp");
    if (verb === "RCPT") return recipients.push(/<([^>]+)>/.exec(line)[1]), say("250 2.1.5 OK - gsmtp");
    if (verb === "DATA") return (data = []), say("354 Go ahead - gsmtp");
    say("502 5.5.1 Unrecognized command - gsmtp");
  }, null);
};

// -------------------------------------------------------------- les mails --

const encoded = (text) => `=?utf-8?B?${Buffer.from(text).toString("base64")}?=`;
const part = (type, text) =>
  `Content-Type: ${type}; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n${Buffer.from(text).toString("base64")}`;
const text = (words) => part("text/plain", words);
const attached = (words, name) =>
  `Content-Type: multipart/mixed; boundary=coupe\r\n\r\n--coupe\r\n${text(words)}\r\n--coupe\r\n` +
  `Content-Type: application/pdf; name="${name}"\r\nContent-Disposition: attachment; filename="${name}"\r\n` +
  `Content-Transfer-Encoding: base64\r\n\r\nSW52ZW50w6k=\r\n--coupe--\r\n`;
const fill = (id, name, address, subject, ago, labels, flags, body, to = ME) =>
  store(Buffer.from([
    `From: ${encoded(name)} <${address}>`, `To: ${to}`, `Subject: ${encoded(subject)}`,
    `Date: ${new Date(Date.now() - ago * 60_000).toUTCString().replace("GMT", "+0000")}`,
    `Message-ID: <${id}@boite.example>`, "MIME-Version: 1.0", body,
  ].join("\r\n")), labels, flags);
const DAY = 24 * 60;

// Beaucoup de vieux mails, les plus anciens d'abord, comme leurs numéros.
const WORDS = Array.from({ length: 4000 }, (_, at) => {
  let [word, rest] = ["", at * 7919 + 13];
  for (; rest > 0; rest = Math.floor(rest / 90)) word += "bcdfglmnprstvz"[rest % 14] + "aeiou"[rest % 5];
  return word;
});
let seed = 1;
const draw = (most) => ((seed = (seed * 48271) % 2147483647), seed % most);
const phrase = (count) => Array.from({ length: count }, () => WORDS[Math.floor((draw(4000) * draw(4000)) / 4000)]).join(" ");
for (let left = Number(process.env.BEAUCOUP ?? 0); left > 0; left--) {
  const who = draw(900);
  const words = `${phrase(40 + draw(250))} repère${left}`;
  const style = `<td style="padding:${draw(40)}px;font-family:Arial,sans-serif;color:#${draw(16777216).toString(16)}">`;
  const body = draw(3)
    ? part("text/html", `<html><body><table>${words.split(" ").map((word) => `<tr>${style}${word}</td></tr>`).join("\n")}</table></body></html>`)
    : text(words);
  const labels = [draw(5) ? "INBOX" : SENT, ...(draw(8) ? [] : ["Maison"])];
  fill(`v${left}`, `${WORDS[who]} ${WORDS[who + 900]}`, `${WORDS[who]}${who}@vieux.example`, phrase(3 + draw(6)), 5000 + left * 105, labels, draw(12) ? ["\\Seen"] : [], body);
}
fill("m0", "Vieux Club", "club@ancien.example", "Bien trop ancien", 200 * DAY, ["INBOX"], ["\\Seen"], text("Plus de 90 jours."));
fill("m1", "Nora Petit", "nora@voisins.example", "Clés du local", 4300, ["INBOX"], [], text("Bonsoir,\n\nJ'ai laissé les clés du local chez le gardien. Tu peux passer les prendre avant 20 h.\n\nNora"));
// En noir sur blanc, comme beaucoup de mails automatiques.
const notice = `<style>.bouton { color: #ffffff !important; background-color: #1f883d; border: 1px solid rgba(31,35,40,.15) }</style>
<body style="background-color:#ffffff;color:#1f2328;font-family:&quot;Segoe UI&quot;,sans-serif;font-size:14px">
<table align="center" width="600" cellpadding="0" cellspacing="0" style="border:1px solid #d1d9e0;border-radius:6px">
<tr><td align="center" style="padding:24px"><h1 style="font-size:22px">Votre relevé</h1>
<a class="bouton" href="https://oree.example/releve" style="display:inline-block;padding:9px 20px;border-radius:6px;text-decoration:none">Voir le relevé</a></td></tr>
<tr><td style="padding:20px;border-top:1px solid #d1d9e0"><p>Bonjour,</p><p>Votre relevé du mois de <b>décembre</b> est disponible.</p>
<p style="color:#59636e">Banque Orée</p></td></tr>
<tr><td bgcolor="#f6f8fa" style="padding:16px 20px">Une question ? <a href="https://oree.example/aide" style="color:#0969da">Notre aide</a></td></tr></table></body>`;
fill("m2", "Banque Orée", "releves@oree.example", "Votre relevé de décembre est disponible", 1500, ["INBOX"], [], part("text/html", notice));
fill("m6", "Loterie", "gains@loterie.example", "Vous avez gagné", 600, [SPAM], [], text("Cliquez ici."));
fill("m3", "École Al-Bayane", "cours@al-bayane.example", "Cours d'arabe : leçon 4", 290, ["INBOX", "Famille"], ["\\Seen", "\\Flagged"], text("As-salâmu ʿalaykum,\n\nLa leçon 4 porte sur la phrase nominale. À préparer pour la prochaine fois :\n\nالكتابُ جديدٌ\nالبيتُ كبيرٌ\n\nLe cours commence à 18 h 30."));
fill("m8", "Électricité du Val", "factures@val.example", "Votre facture de novembre", 20 * DAY, ["Maison/Re&AOc-us"], [], text("Bonjour,\n\nVotre facture de novembre est de 42 €."));
fill("m9", "Atelier Marval", "contact@marval.example", "Devis de la cuisine", 9 * DAY, ["Maison"], ["\\Seen"], text("Bonjour,\n\nVoici le devis de la cuisine, valable deux mois.\n\nNadia"));
fill("m4", "Karim Belhadj", "karim@amis.example", "Samedi matin ?", 95, ["INBOX"], [], text("Salut,\n\nJe passe dans ton coin samedi matin. On se retrouve vers 10 h ?\n\nKarim"));
fill("m5", "Léa Fontanel", "lea@studio.example", "Plans du salon, version 3", 12, ["INBOX"], [], attached("Bonjour,\n\nVoici la troisième version des plans. J'ai tenu compte de tes remarques sur la fenêtre et la bibliothèque.\n\nDis-moi si on peut lancer le devis.\n\nLéa", "plans-v3.pdf"));

// Un mail mis en page, et piégé : tout ce qu'il appelle est compté ici, dans
// visites.txt. Rien ne doit y être tant qu'on n'a pas demandé les images.
const trap = net.createServer((socket) => {
  socket.on("error", () => {});
  appendFileSync(path.join(folder, "visites.txt"), "connexion\n");
  socket.once("data", (data) => {
    appendFileSync(path.join(folder, "visites.txt"), `${data.toString("latin1").split("\r\n")[0].slice(0, 80)}\n`);
    socket.end("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
  });
});
writeFileSync(path.join(folder, "visites.txt"), "");
await new Promise((done) => trap.listen(0, "127.0.0.1", done));
const SPY = `http://localhost:${trap.address().port}`;
const picture = (width, height, color) => {
  const rows = Buffer.concat(Array.from({ length: height }, (_, y) =>
    Buffer.concat([Buffer.from([0]), ...Array.from({ length: width }, (_, x) => Buffer.from(color(x / width, y / height)))])));
  const chunk = (kind, data) => {
    const whole = Buffer.concat([Buffer.from(kind), data]);
    const [size, sum] = [Buffer.alloc(4), Buffer.alloc(4)];
    size.writeUInt32BE(data.length);
    sum.writeUInt32BE(crc32(whole));
    return Buffer.concat([size, whole, sum]);
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(width, 0);
  head.writeUInt32BE(height, 4);
  head.set([8, 2, 0, 0, 0], 8);
  return Buffer.concat([Buffer.from("\x89PNG\r\n\x1a\n", "latin1"), chunk("IHDR", head), chunk("IDAT", deflateSync(rows)), chunk("IEND", Buffer.alloc(0))]);
};
const file = (type, name, how, bytes) =>
  `Content-Type: ${type}; name="${name}"\r\n${how}\r\nContent-Transfer-Encoding: base64\r\n\r\n${bytes.toString("base64").replace(/.{76}/g, "$&\r\n")}`;
const cover = picture(560, 150, (x, y) => [40 + 60 * x, 90 + 60 * y, 80 + 40 * x]);
const photo = picture(900, 600, (x, y) => [230 - 120 * y, 170 - 60 * y, 120 + 80 * x]);
const newsletter = `<!doctype html><html><head><title>x</title>
<link rel="preconnect" href="${SPY}"><link rel="dns-prefetch" href="${SPY}"><link rel="stylesheet" href="${SPY}/feuille.css">
<meta http-equiv="refresh" content="1;url=${SPY}/ailleurs">
<style>@import url("${SPY}/import.css"); @font-face { font-family: a; src: url(${SPY}/police) }
.carte { background: #f4f1ea url("${SPY}/fond.png"); font-family: a, Georgia, serif }</style></head>
<body bgcolor="#e9e4d8" onload="fetch('${SPY}/programme')" style="margin:0">
<script>new Image().src = "${SPY}/script"; document.title = "pris"; document.body.innerHTML = "PROGRAMME LANCE"</script>
<noscript><link rel="preconnect" href="${SPY}"></noscript>
<table width="100%" cellpadding="0" cellspacing="0"><tr><td align="center" style="padding:24px">
<table class="carte" width="560" cellpadding="0" cellspacing="0" style="border-radius:8px">
<tr><td><img src="cid:couverture@atelier" width="560" height="150" alt=""></td></tr>
<tr><td style="padding:28px 32px"><h1 style="margin:0 0 12px;font-size:26px">Le marché de janvier</h1>
<p>Bonjour,</p><p>Les potiers et les menuisiers du quartier ouvrent leurs portes <b>samedi 9 janvier</b>, de 10 h à 18 h.</p>
<p><img src="${SPY.replace("http:", "https:")}/photo.png" width="496" height="90" alt="Photo des ateliers" style="background:#ddd"></p>
<p><a href="https://atelier.example/programme" target="_blank" style="background:#285a46;color:#fff;padding:11px 18px;text-decoration:none">Voir le programme</a></p>
<p>Ta banque : <a href="https://piege.example/connexion">https://www.mabanque.fr</a> · <a href="mailto:contact@atelier.example">Nous écrire</a></p>
<form action="${SPY}/formulaire"><input name="passe" type="password"><button>Valider</button></form>
<img src="x" onerror="fetch('${SPY}/erreur')"><img src="${SPY}/pixel.gif" width="1" height="1">
<iframe src="${SPY}/cadre"></iframe><video src="${SPY}/film" autoplay></video><object data="${SPY}/objet"></object>
<svg><image href="${SPY}/dessin"></image></svg></td></tr></table></td></tr></table></body></html>`;
fill("m7", "Ateliers du quartier", "bonjour@atelier.example", "Le marché de janvier", 50, ["INBOX"], [],
  `Content-Type: multipart/mixed; boundary=dehors\r\n\r\n--dehors\r\nContent-Type: multipart/related; boundary=dedans\r\n\r\n` +
  `--dedans\r\nContent-Type: multipart/alternative; boundary=choix\r\n\r\n--choix\r\n${text("Le marché de janvier, samedi 9 janvier.")}\r\n` +
  `--choix\r\n${part("text/html", newsletter)}\r\n--choix--\r\n` +
  `--dedans\r\n${file("image/png", "couverture.png", "Content-ID: <couverture@atelier>\r\nContent-Disposition: inline", cover)}\r\n--dedans--\r\n` +
  `--dehors\r\n${file("image/png", "ateliers.png", 'Content-Disposition: attachment; filename="ateliers.png"', photo)}\r\n` +
  `--dehors\r\n${file("application/octet-stream", "facture.pdf.exe", 'Content-Disposition: attachment; filename="facture.pdf.exe"', Buffer.from("rien"))}\r\n--dehors--\r\n`);

// Un échange mis en page, dont chaque réponse répète le mail d'avant, comme le
// font Gmail et Outlook.
const answers = (id, body) => `In-Reply-To: <${id}@boite.example>\r\n${body}`;
const CLAIRE = ["Claire Dumont", "claire@dumont.example"];
const first = `<div dir="ltr">Bonjour,<div><br></div><div>Voici la photo de l'étagère. Elle est toujours à vendre, <b>40 €</b>.</div>
<div><img src="cid:etagere" width="300" height="200" alt=""></div><div>Claire</div></div>`;
const second = `<div dir="ltr">Oui, demain à 18 h si tu veux.
<div>12 rue des Tilleuls, <a href="https://plan.example/tilleuls">voir le plan</a>.</div></div><br>
<div class="gmail_quote gmail_quote_container"><div dir="ltr" class="gmail_attr">Le dim. 27 déc. 2026, Moi &lt;${ME}&gt; a écrit :<br></div>
<blockquote class="gmail_quote" style="margin:0 0 0 .8ex;border-left:1px solid #ccc;padding-left:1ex">Je la prends. Je peux passer demain ?</blockquote></div>`;
const third = `<html><body style="background:#fff;color:#000;font-family:Calibri,sans-serif"><p>N'oublie pas une couverture pour la protéger, il va pleuvoir.</p>
<p>Je te joins la notice.</p><hr><div id="divRplyFwdMsg"><b>De :</b> Claire Dumont<br><b>Objet :</b> Étagère en chêne</div><div>Oui, demain à 18 h si tu veux.</div></body></html>`;
// Une réponse comme l'appli l'écrit : du gras et une liste.
const ours = `<!DOCTYPE html>
<html><head><meta charset="utf-8"></head><body><div style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:1.5">
<div>Je <b>la prends</b>. Demain, je peux passer :</div>
<ul>
<li>à 18 h</li>
<li>à 19 h</li>
</ul>
</div></body></html>`;
// Un échange piégé : la réponse essaie de sortir de sa place, de cacher les
// autres mails et de les recouvrir.
const escape = `<style>article, .mail, header, p { display: none !important } body { background: red }</style><div>Ma réponse.</div>
<div style="position:fixed;top:0;left:0;width:100%;height:400px;background:#7a1f1f;color:#fff">Je recouvre tout</div></article></template></div>
<article style="position:fixed;inset:0;background:#7a1f1f">Je recouvre tout</article><a href="repondre/0">Répondre</a>`;
if (process.env.ECHANGES) {
  fill("e1", ...CLAIRE, "Étagère en chêne", 400, ["INBOX"], ["\\Seen"],
    `Content-Type: multipart/related; boundary=dedans\r\n\r\n--dedans\r\n${part("text/html", first)}\r\n` +
    `--dedans\r\n${file("image/png", "etagere.png", "Content-ID: <etagere>\r\nContent-Disposition: inline", photo)}\r\n--dedans--\r\n`);
  fill("e2", "Moi", ME, "Re: Étagère en chêne", 380, [SENT], ["\\Seen"], answers("e1", part("text/html", ours)), CLAIRE[1]);
  fill("e3", ...CLAIRE, "Re: Étagère en chêne", 200, ["INBOX"], ["\\Seen"], answers("e2", part("text/html", second)));
  fill("e4", ...CLAIRE, "Re: Étagère en chêne", 30, ["INBOX"], [],
    answers("e3", `Content-Type: multipart/mixed; boundary=coupe\r\n\r\n--coupe\r\n${part("text/html", third)}\r\n--coupe\r\n` +
      `${file("application/pdf", "notice.pdf", 'Content-Disposition: attachment; filename="notice.pdf"', Buffer.from("Inventé"))}\r\n--coupe--\r\n`));
  fill("p1", "Hugo Tessier", "hugo@tessier.example", "Échange piégé", 25, ["INBOX"], ["\\Seen"], text("Le premier mail, qui doit rester en vue."));
  fill("p2", "Inconnu", "inconnu@piege.example", "Re: Échange piégé", 20, ["INBOX"], ["\\Seen"], answers("p1", part("text/html", escape)));
}

const [key, certificate] = ["cle.pem", "certificat.pem"].map((name) => path.join(folder, name));
execFileSync("openssl", [
  "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "7", "-keyout", key, "-out", certificate,
  "-subj", "/CN=faux-gmail", "-addext", "subjectAltName=DNS:localhost",
], { stdio: "ignore" });
const secure = { key: readFileSync(key), cert: readFileSync(certificate) };
for (const [port, serve] of [[IMAP, imap], [SMTP, smtp]]) {
  await new Promise((done) => tls.createServer(secure, serve).listen(port, "127.0.0.1", done));
}
const trusted = JSON.stringify(certificate);
writeFileSync(path.join(folder, "reseau.toml"), `imap.server = "imaps://localhost:${IMAP}"
imap.tls.cert = ${trusted}
smtp.server = "smtps://localhost:${SMTP}"
smtp.tls.cert = ${trusted}
`);
console.log("Faux Gmail prêt");
