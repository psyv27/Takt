import { createHash } from 'node:crypto';

// Community text history is protected in transit by the Accounts HTTPS
// service. It is NOT end-to-end encrypted: the server stores readable text.
// Keep nonce receipts separate so an ambiguous retry cannot duplicate a
// recently pruned message, without retaining the message text indefinitely.
export const messageSchema = `
  CREATE TABLE message_receipts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    channel_id INTEGER NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
    sender_id INTEGER NOT NULL REFERENCES users(id),
    nonce_hash BLOB NOT NULL CHECK(length(nonce_hash)=32),
    UNIQUE(channel_id, sender_id, nonce_hash)
  ) STRICT;
  CREATE INDEX message_receipts_by_channel ON message_receipts(channel_id, id DESC);
  CREATE TABLE channel_messages (
    id INTEGER PRIMARY KEY REFERENCES message_receipts(id) ON DELETE CASCADE,
    text TEXT NOT NULL CHECK(length(text) BETWEEN 1 AND 500 AND length(CAST(text AS BLOB))<=2000),
    created_at INTEGER NOT NULL CHECK(created_at>=0)
  ) STRICT;
`;

const pageSize = 50;
const perChannel = 500;
const totalMessages = 10000;
const tombstones = 10000;
const validId = n => Number.isSafeInteger(n) && n > 0;
const hashNonce = nonce => createHash('sha256').update(nonce, 'ascii').digest();

export function textMessages(db, { fail, now }) {
  const one = (sql, ...args) => db.prepare(sql).get(...args);
  const run = (sql, ...args) => db.prepare(sql).run(...args);
  const invalid = () => fail(400, 'invalid_request');
  const projection = `r.id AS id, r.sender_id AS senderId, u.username, m.text, m.created_at AS createdAt`;
  const from = `FROM message_receipts r JOIN channel_messages m ON m.id=r.id JOIN users u ON u.id=r.sender_id`;

  function authorize(actor, communityId, channelId) {
    if (!db.isTransaction) throw new Error('A transaction is required for message access');
    if (!validId(communityId) || !validId(channelId)) invalid();
    // The global owner may administer community metadata, but that does not
    // authorize reading or writing chat without actual active membership.
    if (!one(`SELECT 1 FROM channels c
      JOIN community_members member ON member.community_id=c.community_id
      JOIN users u ON u.id=member.user_id AND u.disabled=0
      WHERE c.community_id=? AND c.id=? AND c.kind='text' AND member.user_id=?`,
      communityId, channelId, actor.id)) fail(404, 'not_found');
  }

  function cleanText(raw) {
    if (typeof raw !== 'string' || !raw.isWellFormed()) invalid();
    // Windows edit controls may submit CRLF. Preserve all other intentional
    // spacing and Unicode; do not normalize arbitrary user text to NFC.
    const text = raw.replace(/\r\n/g, '\n');
    if ([...text].length > 500 || Buffer.byteLength(text, 'utf8') > 2000 ||
        /[\p{Cc}\p{Cs}\p{Zl}\p{Zp}\p{Bidi_Control}]/u.test(text.replace(/[\t\n]/g, '')) ||
        !/[^\s\p{Default_Ignorable_Code_Point}\p{M}]/u.test(text)) invalid();
    return text;
  }

  function history(actor, communityId, channelId) {
    authorize(actor, communityId, channelId);
    const messages = db.prepare(`SELECT ${projection} ${from}
      WHERE r.channel_id=? ORDER BY r.id DESC LIMIT ?`)
      .all(channelId, pageSize).reverse().map(message => ({ ...message }));
    return { messages };
  }

  function prune(channelId) {
    // Both history caps are enforced in the same write transaction as insert.
    // Order by monotonically allocated id, not wall clock (which can jump).
    run(`DELETE FROM channel_messages WHERE id IN (
      SELECT m.id FROM message_receipts r JOIN channel_messages m ON m.id=r.id
      WHERE r.channel_id=? ORDER BY r.id DESC LIMIT -1 OFFSET ?
    )`, channelId, perChannel);
    run(`DELETE FROM channel_messages WHERE id IN (
      SELECT id FROM channel_messages ORDER BY id DESC LIMIT -1 OFFSET ?
    )`, totalMessages);
    // A tombstone contains only the nonce digest and sender/channel scope, no
    // message text or text digest. Retained messages always keep their receipt.
    run(`DELETE FROM message_receipts WHERE id IN (
      SELECT r.id FROM message_receipts r LEFT JOIN channel_messages m ON m.id=r.id
      WHERE m.id IS NULL ORDER BY r.id DESC LIMIT -1 OFFSET ?
    )`, tombstones);
  }

  function send(actor, data) {
    if (!data || typeof data !== 'object' || Array.isArray(data) ||
      Object.keys(data).length !== 4 || !['communityId','channelId','text','clientNonce']
        .every(key => Object.hasOwn(data, key))) invalid();
    const { communityId, channelId, clientNonce } = data;
    authorize(actor, communityId, channelId);
    if (typeof clientNonce !== 'string' || !/^[a-f0-9]{32}$/.test(clientNonce)) invalid();
    const text = cleanText(data.text);
    const nonce = hashNonce(clientNonce);
    const receipt = one(`SELECT id FROM message_receipts
      WHERE channel_id=? AND sender_id=? AND nonce_hash=?`, channelId, actor.id, nonce);
    const byId = id => one(`SELECT ${projection} ${from} WHERE r.id=?`, id);
    if (receipt) {
      const message = byId(receipt.id);
      if (!message) fail(409, 'message_expired');
      if (message.text !== text) fail(409, 'nonce_conflict');
      return { communityId, channelId, message: { ...message } };
    }
    const id = run(`INSERT INTO message_receipts(channel_id,sender_id,nonce_hash) VALUES(?,?,?)`,
      channelId, actor.id, nonce).lastInsertRowid;
    run('INSERT INTO channel_messages(id,text,created_at) VALUES(?,?,?)', id, text, now());
    prune(channelId);
    // Do not put message text, nonce, or per-message events in append-only audit;
    // that would defeat history retention. The message row is the only history.
    return { communityId, channelId, message: { ...byId(id) } };
  }

  return { history, send };
}
