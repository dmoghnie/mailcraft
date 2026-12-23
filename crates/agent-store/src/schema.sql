CREATE TABLE IF NOT EXISTS agent_sessions (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    owner text NOT NULL CHECK (length(owner) BETWEEN 1 AND 256),
    started_at timestamptz NOT NULL DEFAULT CURRENT_TIMESTAMP
);

ALTER TABLE agent_sessions
    ADD COLUMN IF NOT EXISTS agent_name text NOT NULL DEFAULT '' CHECK (length(agent_name) <= 80),
    ADD COLUMN IF NOT EXISTS run_name text NOT NULL DEFAULT '' CHECK (length(run_name) <= 160);

-- When the session ended, by its agent or by the person: its credential works no more, and the
-- tasks it held were given back as it ended. A session never starts again.
ALTER TABLE agent_sessions ADD COLUMN IF NOT EXISTS ended_at timestamptz;

-- The person keeps an ended session's scratch tables (its schema, `mc_agent_<id>`): left null or
-- false, they are dropped 30 days after it ended. Null in a backup from before it.
ALTER TABLE agent_sessions ADD COLUMN IF NOT EXISTS tables_kept boolean;

CREATE TABLE IF NOT EXISTS agent_events (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    session_id bigint NOT NULL REFERENCES agent_sessions(id) ON DELETE CASCADE,
    kind text NOT NULL CHECK (length(kind) BETWEEN 1 AND 128),
    created_at timestamptz NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE INDEX IF NOT EXISTS agent_events_by_session
    ON agent_events (session_id, id);

CREATE OR REPLACE FUNCTION notify_agent_event() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('mailcraft_agent_events', NEW.id::text);
    RETURN NEW;
END;
$$;

CREATE OR REPLACE TRIGGER agent_event_inserted
    AFTER INSERT ON agent_events
    FOR EACH ROW EXECUTE FUNCTION notify_agent_event();

CREATE TABLE IF NOT EXISTS agent_memories (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    session_id bigint NOT NULL REFERENCES agent_sessions(id) ON DELETE CASCADE,
    model text NOT NULL CHECK (length(model) BETWEEN 1 AND 256),
    body text NOT NULL CHECK (octet_length(body) BETWEEN 1 AND 65536),
    embedding vector NOT NULL
);

CREATE INDEX IF NOT EXISTS agent_memories_by_session_model
    ON agent_memories (session_id, model);

CREATE TABLE IF NOT EXISTS agent_conversations (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    creator bigint NOT NULL REFERENCES agent_sessions(id),
    is_group boolean NOT NULL
);

CREATE TABLE IF NOT EXISTS agent_conversation_members (
    conversation bigint NOT NULL REFERENCES agent_conversations(id) ON DELETE CASCADE,
    session_id bigint NOT NULL REFERENCES agent_sessions(id),
    PRIMARY KEY (conversation, session_id)
);
CREATE INDEX IF NOT EXISTS agent_conversations_by_member ON agent_conversation_members (session_id, conversation);

CREATE TABLE IF NOT EXISTS agent_messages (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    conversation bigint NOT NULL,
    sender bigint NOT NULL,
    request_id text NOT NULL CHECK (octet_length(request_id) BETWEEN 1 AND 128),
    body text NOT NULL CHECK (octet_length(body) BETWEEN 1 AND 16384),
    reply_to bigint,
    UNIQUE (conversation, id),
    UNIQUE (conversation, sender, request_id),
    FOREIGN KEY (conversation, sender) REFERENCES agent_conversation_members(conversation, session_id),
    FOREIGN KEY (conversation, reply_to) REFERENCES agent_messages(conversation, id)
);

ALTER TABLE agent_conversation_members
    ADD COLUMN IF NOT EXISTS acknowledged bigint NOT NULL DEFAULT 0 CHECK (acknowledged >= 0);

ALTER TABLE agent_conversation_members
    ADD COLUMN IF NOT EXISTS active boolean NOT NULL DEFAULT true;

-- The member left as its session ended: the person still finds the conversation on that
-- session's page. Null in a backup from before it, and for every other member.
ALTER TABLE agent_conversation_members ADD COLUMN IF NOT EXISTS left_on_end boolean;

-- Scratch values are replaceable working data. Durable agent memories and mailboxes have their own tables.
CREATE TABLE IF NOT EXISTS agent_scratch_limits (
    singleton boolean PRIMARY KEY CHECK (singleton),
    run_bytes bigint NOT NULL CHECK (run_bytes BETWEEN 1 AND 1073741824),
    agent_bytes bigint NOT NULL CHECK (agent_bytes BETWEEN run_bytes AND 10737418240)
);
INSERT INTO agent_scratch_limits VALUES (true, 16777216, 67108864) ON CONFLICT DO NOTHING;

CREATE TABLE IF NOT EXISTS agent_scratch (
    session_id bigint NOT NULL REFERENCES agent_sessions(id) ON DELETE CASCADE,
    name text NOT NULL CHECK (octet_length(name) BETWEEN 1 AND 128),
    value text NOT NULL CHECK (octet_length(value) <= 65536),
    PRIMARY KEY (session_id,name)
);

-- A channel is a third kind of conversation: named, with an owner (the conversation's creator)
-- and who may publish and subscribe. Its subscribers are its active members, whose acknowledged
-- cursor is a position in the channel; one who publishes without subscribing is an inactive
-- member, so its messages keep their sender. Only the newest messages are kept.
CREATE TABLE IF NOT EXISTS agent_channels (
    conversation bigint PRIMARY KEY REFERENCES agent_conversations(id) ON DELETE CASCADE,
    name text NOT NULL UNIQUE CHECK (name ~ '^[a-z0-9][a-z0-9._-]{0,63}$'),
    publish_open boolean NOT NULL,
    subscribe_open boolean NOT NULL,
    published bigint NOT NULL DEFAULT 0 CHECK (published >= 0)
);

-- The sessions a channel's owner listed, and what each may do there.
CREATE TABLE IF NOT EXISTS agent_channel_grants (
    conversation bigint NOT NULL REFERENCES agent_channels(conversation) ON DELETE CASCADE,
    session_id bigint NOT NULL REFERENCES agent_sessions(id),
    may_publish boolean NOT NULL,
    may_subscribe boolean NOT NULL,
    PRIMARY KEY (conversation, session_id)
);

-- A channel message's place in its channel, counted from 1; none in other conversations.
ALTER TABLE agent_messages ADD COLUMN IF NOT EXISTS channel_position bigint CHECK (channel_position >= 1);
CREATE UNIQUE INDEX IF NOT EXISTS agent_messages_by_channel_position
    ON agent_messages (conversation, channel_position) WHERE channel_position IS NOT NULL;

-- The task board. A session offers a task; another claims it, holding a lease it renews, and
-- finishes it. A lapsed lease frees the task. Claiming grants nothing beyond the task itself.
CREATE TABLE IF NOT EXISTS agent_tasks (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    offerer bigint NOT NULL REFERENCES agent_sessions(id),
    title text NOT NULL CHECK (length(title) BETWEEN 1 AND 200),
    body text NOT NULL CHECK (octet_length(body) <= 16384),
    -- Who it is for: one session, the active members of a conversation, or (both null) any session.
    for_session bigint REFERENCES agent_sessions(id),
    for_conversation bigint REFERENCES agent_conversations(id),
    -- The conversation it came from, a link only: it gives no one access to that conversation.
    origin bigint REFERENCES agent_conversations(id),
    parent bigint REFERENCES agent_tasks(id),
    depth integer NOT NULL DEFAULT 0 CHECK (depth >= 0),
    state text NOT NULL DEFAULT 'offered' CHECK (state IN ('offered','claimed','done','failed','withdrawn')),
    claimer bigint REFERENCES agent_sessions(id),
    lease_until timestamptz,
    result text CHECK (octet_length(result) <= 16384),
    offered_at timestamptz NOT NULL DEFAULT CURRENT_TIMESTAMP,
    CHECK (for_session IS NULL OR for_conversation IS NULL),
    CHECK (state <> 'claimed' OR (claimer IS NOT NULL AND lease_until IS NOT NULL)),
    CHECK (state = 'claimed' OR lease_until IS NULL),
    CHECK (state <> 'offered' OR claimer IS NULL)
);
CREATE INDEX IF NOT EXISTS agent_tasks_by_offerer ON agent_tasks (offerer, state);
CREATE INDEX IF NOT EXISTS agent_tasks_claimed ON agent_tasks (lease_until) WHERE state = 'claimed';

-- Each task's history. A null session is the person, acting in the window.
CREATE TABLE IF NOT EXISTS agent_task_events (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    task bigint NOT NULL REFERENCES agent_tasks(id) ON DELETE CASCADE,
    -- 'ended': given back because its claimer's session ended (version 7), or because the session
    -- it was offered to alone ended before claiming it.
    kind text NOT NULL CHECK (kind IN ('offered','claimed','released','lapsed','done','failed','withdrawn','reassigned','ended')),
    session_id bigint REFERENCES agent_sessions(id),
    created_at timestamptz NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE INDEX IF NOT EXISTS agent_task_events_by_task ON agent_task_events (task, id);

-- Advice asked and given on a task, with its author.
CREATE TABLE IF NOT EXISTS agent_task_replies (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    task bigint NOT NULL REFERENCES agent_tasks(id) ON DELETE CASCADE,
    author bigint NOT NULL REFERENCES agent_sessions(id),
    body text NOT NULL CHECK (octet_length(body) BETWEEN 1 AND 16384),
    created_at timestamptz NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE INDEX IF NOT EXISTS agent_task_replies_by_task ON agent_task_replies (task, id);

-- Scripts agents write and review. Kept scripts live in the plugin library on disk; a draft
-- becomes one only when the person approves it in the window. A draft's text never changes:
-- a change is a new draft naming the one it revises.
CREATE TABLE IF NOT EXISTS agent_script_drafts (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    author bigint NOT NULL REFERENCES agent_sessions(id) ON DELETE CASCADE,
    name text NOT NULL CHECK (name ~ '^[a-z][a-z0-9_]{0,39}$'),
    about text NOT NULL CHECK (char_length(about) BETWEEN 1 AND 500),
    params jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(params) = 'array' AND octet_length(params::text) <= 8192),
    source text NOT NULL CHECK (char_length(source) BETWEEN 1 AND 20000),
    base_script text CHECK (base_script ~ '^[a-z][a-z0-9_]{0,39}$'),
    base_draft bigint REFERENCES agent_script_drafts(id) ON DELETE SET NULL,
    state text NOT NULL DEFAULT 'draft' CHECK (state IN ('draft','reviewed','proposed','kept','rejected')),
    from_mail boolean NOT NULL
);
CREATE INDEX IF NOT EXISTS agent_script_drafts_by_author ON agent_script_drafts (author, id);

-- The revision of the kept script a draft changes, as the window recorded it when the person let
-- the draft be written: a later edit of that script stops the draft being kept over it.
ALTER TABLE agent_script_drafts
    ADD COLUMN IF NOT EXISTS base_revision text CHECK (base_revision ~ '^[0-9a-f]{64}$');

CREATE TABLE IF NOT EXISTS agent_script_shares (
    draft bigint NOT NULL REFERENCES agent_script_drafts(id) ON DELETE CASCADE,
    session_id bigint REFERENCES agent_sessions(id) ON DELETE CASCADE,
    conversation bigint REFERENCES agent_conversations(id) ON DELETE CASCADE,
    CHECK ((session_id IS NULL) <> (conversation IS NULL)),
    UNIQUE (draft, session_id),
    UNIQUE (draft, conversation)
);
CREATE INDEX IF NOT EXISTS agent_script_shares_by_session ON agent_script_shares (session_id);
CREATE INDEX IF NOT EXISTS agent_script_shares_by_conversation ON agent_script_shares (conversation);

CREATE TABLE IF NOT EXISTS agent_script_reviews (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    draft bigint NOT NULL REFERENCES agent_script_drafts(id) ON DELETE CASCADE,
    reviewer bigint NOT NULL REFERENCES agent_sessions(id) ON DELETE CASCADE,
    verdict text NOT NULL CHECK (verdict IN ('keep','change','reject')),
    notes text NOT NULL CHECK (octet_length(notes) <= 8192),
    UNIQUE (draft, reviewer)
);

-- Scratch tables a session shares to read: one of its own tables, by name, with another session
-- or with a conversation's active members. The tables themselves are in each session's schema
-- (`mc_agent_<id>`), which backups leave out.
CREATE TABLE IF NOT EXISTS agent_table_shares (
    session_id bigint NOT NULL REFERENCES agent_sessions(id) ON DELETE CASCADE,
    table_name text NOT NULL CHECK (octet_length(table_name) BETWEEN 1 AND 63),
    grantee_session bigint REFERENCES agent_sessions(id) ON DELETE CASCADE,
    grantee_conversation bigint REFERENCES agent_conversations(id) ON DELETE CASCADE,
    CHECK ((grantee_session IS NULL) <> (grantee_conversation IS NULL)),
    UNIQUE (session_id, table_name, grantee_session),
    UNIQUE (session_id, table_name, grantee_conversation)
);
CREATE INDEX IF NOT EXISTS agent_table_shares_by_session ON agent_table_shares (grantee_session);
CREATE INDEX IF NOT EXISTS agent_table_shares_by_conversation ON agent_table_shares (grantee_conversation);

-- The business hub: the person's deals. A deal links to a contact, tasks and conversations
-- MailCraft already has, by their keys, never a copy of them: tasks stay in the accounts' own
-- data and keep syncing. Agents change deals only as the person allows, one change at a time.
CREATE TABLE IF NOT EXISTS agent_hub_deals (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    uid text NOT NULL UNIQUE CHECK (uid ~ '^[A-Za-z0-9._@-]{1,128}$'),
    title text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    organisation text NOT NULL DEFAULT '' CHECK (char_length(organisation) <= 200),
    contact_account text CHECK (char_length(contact_account) BETWEEN 1 AND 256),
    contact_uid text CHECK (char_length(contact_uid) BETWEEN 1 AND 1024),
    stage text NOT NULL CHECK (stage IN ('lead','proposal','won','lost')),
    value text CHECK (value ~ '^[0-9]{1,15}([.][0-9]{1,4})?$'),
    currency text CHECK (currency ~ '^[A-Z]{3}$'),
    next_step date,
    -- The agent session whose change, allowed by the person, it last took; null: the person's
    -- own, or MailCraft's AI's that they approved.
    changed_by bigint REFERENCES agent_sessions(id) ON DELETE SET NULL,
    updated_at timestamptz NOT NULL DEFAULT CURRENT_TIMESTAMP,
    CHECK ((contact_account IS NULL) = (contact_uid IS NULL)),
    CHECK ((value IS NULL) = (currency IS NULL))
);

-- What a deal links to: one of MailCraft's tasks (its account and uid) or a message (its
-- account and key), such as the conversation the deal came from.
CREATE TABLE IF NOT EXISTS agent_hub_links (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    deal bigint NOT NULL REFERENCES agent_hub_deals(id) ON DELETE CASCADE,
    kind text NOT NULL CHECK (kind IN ('task','message')),
    account text NOT NULL CHECK (char_length(account) BETWEEN 1 AND 256),
    item text NOT NULL CHECK (char_length(item) BETWEEN 1 AND 2048),
    UNIQUE (deal, kind, item)
);
CREATE INDEX IF NOT EXISTS agent_hub_links_by_deal ON agent_hub_links (deal, id);

-- A linked message's Message-ID, once the window knows it: a move gives the message a new key
-- (`item`), and the window finds it again by this and changes the link. Null in a backup from
-- before it, and for a task.
ALTER TABLE agent_hub_links ADD COLUMN IF NOT EXISTS message_id text
    CHECK (message_id IS NULL OR (kind = 'message' AND char_length(message_id) BETWEEN 1 AND 998 AND message_id !~ '\s'));

-- Search by meaning's vectors, one set an account (`mail/meanings.rs`). Mail-derived, so kept
-- in a schema of their own that grants nothing to PUBLIC: a scratch role, or anything else run
-- as one, can't read them. Never in the store's own backup, `agent-store-backup.json`
-- (`backup/format.rs::TABLES`): they can be made again, and they would pass its size cap. A copy
-- of the store's database files holds them, as it holds everything in the store: one made by
-- `backup-agent-store` on macOS (`pg_basebackup`), by `mailcraft-cli backup` with MailCraft
-- quit, or by copying the data folder. Such a copy is of the person's own data folder, which
-- holds the mail they were made from.
CREATE SCHEMA IF NOT EXISTS mail;
REVOKE ALL ON SCHEMA mail FROM PUBLIC;

-- The model (its server and name) that made an account's vectors, and how many parts each has.
CREATE TABLE IF NOT EXISTS mail.meaning_sets (
    id integer GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    account text NOT NULL UNIQUE CHECK (char_length(account) BETWEEN 1 AND 256),
    model text NOT NULL CHECK (octet_length(model) BETWEEN 1 AND 4096),
    dims integer NOT NULL CHECK (dims BETWEEN 1 AND 8192)
);

-- A message's vector: its identity (the u64 with its top bit flipped, so bigint order is u64
-- order and the key pages in it) and the quantized parts as they are (-127..=127, exact in a
-- half float), so the inner product is the file index's likeness to the unit.
CREATE TABLE IF NOT EXISTS mail.meanings (
    set_id integer NOT NULL REFERENCES mail.meaning_sets(id) ON DELETE CASCADE,
    identity bigint NOT NULL,
    embedding halfvec NOT NULL,
    PRIMARY KEY (set_id, identity)
);

-- The records of the documents MailCraft indexed in the folders the person granted its AI
-- (`documents/records.rs`, fork issue 213): where each is and where it came from, never what it
-- says. They name the person's own files, so they're kept in a schema of their own that grants
-- nothing to PUBLIC, as the mail's vectors are: a scratch role, or anything else run as one,
-- can't read them. Never in the store's own backup (`backup/format.rs::TABLES`): the window
-- makes them again from its index at every start.
CREATE SCHEMA IF NOT EXISTS documents;
REVOKE ALL ON SCHEMA documents FROM PUBLIC;

CREATE TABLE IF NOT EXISTS documents.records (
    id text PRIMARY KEY CHECK (id ~ '^s[0-9a-f]{10}$'),
    folder text NOT NULL CHECK (char_length(folder) BETWEEN 1 AND 64),
    path text NOT NULL CHECK (char_length(path) BETWEEN 1 AND 512),
    source text NOT NULL CHECK (char_length(source) <= 80),
    source_name text NOT NULL DEFAULT '' CHECK (char_length(source_name) <= 80),
    source_id text NOT NULL DEFAULT '' CHECK (char_length(source_id) <= 120),
    item_date bigint NOT NULL,
    size bigint NOT NULL CHECK (size >= 0),
    modified bigint NOT NULL,
    indexed bigint NOT NULL,
    hash text NOT NULL CHECK (char_length(hash) <= 64),
    kind text NOT NULL CHECK (kind IN ('text','pdf','office','picture','scan','unread','other')),
    pages integer CHECK (pages IS NULL OR pages >= 0),
    cut boolean NOT NULL DEFAULT false,
    UNIQUE (folder, path)
);
-- Found by where they came from: a source's items, and one item by its id there.
CREATE INDEX IF NOT EXISTS documents_records_source ON documents.records (source, source_id);
