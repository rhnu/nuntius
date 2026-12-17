-- Discord snowflakes use eight big-endian bytes so the full unsigned range is preserved.
CREATE TABLE user_settings (
    user_id BLOB PRIMARY KEY CHECK(length(user_id) = 8 AND user_id <> zeroblob(8)),
    translation TEXT NOT NULL DEFAULT 'off' CHECK(translation IN ('off', 'zh', 'zh-hk')),
    ttl INTEGER NOT NULL DEFAULT 300 CHECK(ttl BETWEEN 0 AND 300)
) STRICT;

-- A picker may outlive deletion of a saved reply. Never reuse its row ID.
CREATE TABLE quick_replies (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id BLOB NOT NULL CHECK(length(user_id) = 8 AND user_id <> zeroblob(8)),
    name TEXT NOT NULL CHECK(length(name) BETWEEN 1 AND 80),
    body TEXT NOT NULL CHECK(length(body) BETWEEN 1 AND 2000),
    UNIQUE(user_id, name)
) STRICT;
CREATE INDEX reply_pages ON quick_replies(user_id, id);

CREATE TABLE deliveries (
    id TEXT PRIMARY KEY CHECK(length(id) BETWEEN 1 AND 128),
    user_id BLOB NOT NULL CHECK(length(user_id) = 8 AND user_id <> zeroblob(8)),
    guild_id BLOB CHECK(length(guild_id) = 8 AND guild_id <> zeroblob(8)),
    channel_id BLOB NOT NULL CHECK(length(channel_id) = 8 AND channel_id <> zeroblob(8)),
    locale TEXT NOT NULL CHECK(length(locale) BETWEEN 1 AND 32),
    ttl INTEGER NOT NULL CHECK(ttl BETWEEN 0 AND 300),
    state TEXT NOT NULL DEFAULT 'in_flight'
        CHECK(state IN ('in_flight', 'sent', 'rejected', 'unknown', 'compensated')),
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    finished_at INTEGER,
    message_id BLOB UNIQUE CHECK(length(message_id) = 8 AND message_id <> zeroblob(8)),
    sent_at INTEGER CHECK(sent_at >= 0),
    CHECK((state = 'in_flight') = (finished_at IS NULL)),
    CHECK((message_id IS NULL) = (sent_at IS NULL)),
    CHECK(state <> 'sent' OR message_id IS NOT NULL)
) STRICT;
CREATE INDEX deliveries_terminal ON deliveries(finished_at)
    WHERE state IN ('sent', 'rejected', 'compensated');

-- One outstanding task per delivery, private response or notification nonce.
-- Terminal rows retain retry history and deduplication IDs, never payloads.
CREATE TABLE jobs (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK(kind IN ('delete', 'private', 'notify')),
    -- A notification has no next deadline while its Discord POST is in flight.
    due_at INTEGER CHECK(due_at >= 0),
    attempts INTEGER NOT NULL DEFAULT 0 CHECK(attempts >= 0),
    revision INTEGER NOT NULL DEFAULT 0 CHECK(revision >= 0),
    finished_at INTEGER,
    failure TEXT,
    delivery_id TEXT UNIQUE REFERENCES deliveries(id),
    token BLOB CHECK(length(token) > 40),
    expires_at INTEGER CHECK(expires_at > 0),
    recipient BLOB CHECK(length(recipient) = 8 AND recipient <> zeroblob(8)),
    content TEXT CHECK(length(content) BETWEEN 1 AND 2000),
    CHECK((kind = 'delete') = (delivery_id IS NOT NULL)),
    CHECK(kind = 'notify' OR due_at IS NOT NULL),
    CHECK((kind = 'notify') = (recipient IS NOT NULL)),
    CHECK((kind = 'notify' AND finished_at IS NULL) = (content IS NOT NULL)),
    CHECK(kind <> 'notify' OR (length(id) BETWEEN 3 AND 27 AND expires_at IS NULL)),
    CHECK(kind <> 'private' OR expires_at IS NOT NULL),
    CHECK((expires_at IS NOT NULL AND finished_at IS NULL) = (token IS NOT NULL)),
    CHECK(failure IS NULL OR finished_at IS NOT NULL)
) STRICT;
CREATE INDEX jobs_due ON jobs(kind, due_at, id) WHERE finished_at IS NULL;
CREATE INDEX jobs_terminal ON jobs(finished_at) WHERE finished_at IS NOT NULL;

PRAGMA application_id = 0x4e554e54;
PRAGMA user_version = 1;
