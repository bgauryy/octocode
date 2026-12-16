PRAGMA application_id=1329678147;
PRAGMA user_version=1;

CREATE TABLE workspaces (
  workspace TEXT PRIMARY KEY CHECK(length(trim(workspace))>0),
  coordinationScope TEXT NOT NULL CHECK(length(trim(coordinationScope))>0)
) STRICT;
CREATE INDEX workspaces_scope ON workspaces(coordinationScope,workspace);
CREATE TRIGGER workspaces_immutable BEFORE UPDATE ON workspaces BEGIN
  SELECT RAISE(ABORT,'Workspace coordination scope is immutable');
END;
CREATE TRIGGER workspaces_scope_immutable BEFORE INSERT ON workspaces
WHEN EXISTS(SELECT 1 FROM workspaces WHERE workspace=NEW.workspace AND coordinationScope IS NOT NEW.coordinationScope) BEGIN
  SELECT RAISE(ABORT,'Workspace coordination scope is immutable');
END;

CREATE TABLE sessions (
  id TEXT PRIMARY KEY CHECK(length(trim(id))>0), workspace TEXT NOT NULL REFERENCES workspaces(workspace),
  name TEXT NOT NULL CHECK(length(name) BETWEEN 1 AND 256 AND length(trim(name))>0),
  vendor TEXT NOT NULL CHECK(length(vendor) BETWEEN 1 AND 256 AND length(trim(vendor))>0),
  vendorSession TEXT CHECK(vendorSession IS NULL OR (length(vendorSession) BETWEEN 1 AND 256 AND length(trim(vendorSession))>0)),
  branch TEXT, expiresAt INTEGER NOT NULL,
  task TEXT NOT NULL DEFAULT '' CHECK(length(task)<=256), status TEXT NOT NULL DEFAULT 'unknown'
  CHECK(status IN ('available','busy','blocked','unknown')), UNIQUE(id,workspace)) STRICT;

CREATE TRIGGER sessions_identity_immutable BEFORE UPDATE OF id,workspace,vendor ON sessions
WHEN NEW.id IS NOT OLD.id OR NEW.workspace IS NOT OLD.workspace OR NEW.vendor IS NOT OLD.vendor BEGIN
  SELECT RAISE(ABORT,'Agent identity is immutable; create a new session');
END;

CREATE TRIGGER sessions_no_replace BEFORE INSERT ON sessions
WHEN EXISTS(SELECT 1 FROM sessions WHERE id=NEW.id) BEGIN
  SELECT RAISE(ABORT,'Agent identity is immutable; update its existing profile');
END;

CREATE TABLE subscriptions (
  session TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE, topic TEXT NOT NULL CHECK(length(topic) BETWEEN 1 AND 256),
  PRIMARY KEY(session, topic)
  ) STRICT;

CREATE TABLE leases (
  id INTEGER PRIMARY KEY AUTOINCREMENT, workspace TEXT NOT NULL, path TEXT NOT NULL,
  kind TEXT NOT NULL CHECK(kind IN ('file','tree')), owner TEXT NOT NULL,
  acquiredAt INTEGER NOT NULL DEFAULT (CAST(unixepoch('subsec')*1000 AS INTEGER)),
  refreshedAt INTEGER NOT NULL DEFAULT (CAST(unixepoch('subsec')*1000 AS INTEGER)),
  expiresAt INTEGER NOT NULL CHECK(expiresAt<=refreshedAt+600000),
  reasoning TEXT NOT NULL, pathKey TEXT NOT NULL,
  FOREIGN KEY(owner,workspace) REFERENCES sessions(id,workspace)) STRICT;

-- One queued lock request per identity. It holds nothing; the runtime grants
-- every target at once when all are free, oldest wait first.
CREATE TABLE lease_waits (
  id INTEGER PRIMARY KEY AUTOINCREMENT, workspace TEXT NOT NULL,
  owner TEXT NOT NULL UNIQUE,
  targets TEXT NOT NULL CHECK(json_valid(targets) AND json_array_length(targets) BETWEEN 1 AND 32),
  reasoning TEXT NOT NULL CHECK(length(trim(reasoning))>0),
  leaseTtlMs INTEGER NOT NULL CHECK(leaseTtlMs BETWEEN 1000 AND 600000),
  createdAt INTEGER NOT NULL, expiresAt INTEGER NOT NULL CHECK(expiresAt>createdAt),
  FOREIGN KEY(owner,workspace) REFERENCES sessions(id,workspace)) STRICT;

CREATE TABLE "messages" (
  id INTEGER PRIMARY KEY AUTOINCREMENT, sender TEXT NOT NULL REFERENCES sessions(id),
  target TEXT NOT NULL, topic TEXT, parts TEXT NOT NULL CHECK(json_valid(parts) AND json_type(parts)='array' AND json_array_length(parts)>0), key TEXT NOT NULL,
  replyRequired INTEGER NOT NULL DEFAULT 0 CHECK(replyRequired IN (0,1)),
  expiresAt INTEGER NOT NULL, reasoning TEXT NOT NULL, wake TEXT NOT NULL DEFAULT 'passive' CHECK(wake IN ('action','passive')), contextId TEXT
  CHECK(contextId IS NULL OR (typeof(contextId)='text' AND length(contextId) BETWEEN 1 AND 128 AND contextId NOT GLOB '*[^A-Za-z0-9._:-]*')), replyTo INTEGER REFERENCES messages(id)
  CHECK(replyTo IS NULL OR (typeof(replyTo)='integer' AND replyTo BETWEEN 1 AND 9007199254740991)), ttlMs INTEGER NOT NULL DEFAULT 3600000
  CHECK(typeof(ttlMs)='integer' AND ttlMs BETWEEN 1000 AND 86400000),
  outcome TEXT CHECK(outcome IS NULL OR outcome IN ('completed','failed','rejected','canceled')),
  CHECK((replyTo IS NULL)=(outcome IS NULL)), UNIQUE(sender, key)
  ) STRICT;

-- One projection owns the public message payload for both history reads and full-text indexing.
CREATE VIEW message_payload AS
SELECT id,json_patch(json_object('messageId',id,'parts',json(parts),'expiresAt',expiresAt,'ttlMs',ttlMs,
  'reasoning',reasoning,'wake',wake,'replyRequired',json(CASE replyRequired WHEN 1 THEN 'true' ELSE 'false' END),'key',key),
  json_object('topic',topic,'contextId',contextId,'replyTo',replyTo,'outcome',outcome)) AS data
FROM messages;

CREATE TABLE deliveries (
  message INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
  recipient TEXT NOT NULL REFERENCES sessions(id), acknowledgedAt INTEGER,
  PRIMARY KEY(message, recipient)
  ) STRICT;

CREATE TABLE dispatches (
  message INTEGER NOT NULL, recipient TEXT NOT NULL,
  token TEXT NOT NULL, transport TEXT NOT NULL,
  state TEXT NOT NULL CHECK(state IN ('staged','submitted','uncertain','ready')),
  attemptedAt INTEGER NOT NULL, submittedAt INTEGER, error TEXT,
  CHECK((state='submitted')=(submittedAt IS NOT NULL)),
  CHECK(state NOT IN ('staged','submitted') OR error IS NULL),
  CHECK(state<>'uncertain' OR error IS NOT NULL),
  PRIMARY KEY(message,recipient),
  FOREIGN KEY(message,recipient) REFERENCES deliveries(message,recipient)
) STRICT;

CREATE TABLE records (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  path TEXT NOT NULL REFERENCES workspaces(workspace) CHECK(length(trim(path))>0),
  "from" TEXT NOT NULL REFERENCES sessions(id), "to" TEXT,
  type TEXT NOT NULL CHECK(length(trim(type))>0),
  timestamp INTEGER NOT NULL CHECK(typeof(timestamp)='integer' AND timestamp>=0),
  branch TEXT, data TEXT NOT NULL CHECK(json_valid(data)),
  entityId TEXT, key TEXT CHECK(type<>'document' OR key IS NOT NULL), UNIQUE("from",type,key)
) STRICT;

CREATE TABLE "attachments" (
  session TEXT PRIMARY KEY REFERENCES sessions(id),
  transport TEXT NOT NULL CHECK(transport IN ('raw','claude','codex','opencode','grok')),
  endpoint TEXT, updatedAt INTEGER NOT NULL
) STRICT;

CREATE TABLE peer_revisions (coordinationScope TEXT PRIMARY KEY, revision INTEGER NOT NULL CHECK(revision>=0)) STRICT;

CREATE TABLE peer_views (
  session TEXT NOT NULL REFERENCES sessions(id), consumer TEXT NOT NULL,
  generation TEXT NOT NULL, snapshot TEXT NOT NULL CHECK(json_valid(snapshot) AND json_type(snapshot)='object'),
  PRIMARY KEY(session,consumer)
) STRICT;

CREATE TRIGGER deliveries_scope BEFORE INSERT ON deliveries
WHEN EXISTS(SELECT 1 FROM messages WHERE id=NEW.message) AND EXISTS(SELECT 1 FROM sessions WHERE id=NEW.recipient)
AND NOT EXISTS (
  SELECT 1 FROM messages m JOIN sessions sender ON sender.id=m.sender
  JOIN workspaces origin ON origin.workspace=sender.workspace
  JOIN sessions recipient ON recipient.id=NEW.recipient
  JOIN workspaces destination ON destination.workspace=recipient.workspace
  WHERE m.id=NEW.message AND origin.coordinationScope=destination.coordinationScope
) BEGIN
  SELECT RAISE(ABORT,'Delivery recipient must share the sender repository scope');
END;

CREATE TRIGGER deliveries_immutable BEFORE UPDATE ON deliveries
WHEN NEW.message IS NOT OLD.message OR NEW.recipient IS NOT OLD.recipient
  OR (OLD.acknowledgedAt IS NOT NULL AND NEW.acknowledgedAt IS NOT OLD.acknowledgedAt) BEGIN
  SELECT CASE WHEN NEW.message IS NOT OLD.message OR NEW.recipient IS NOT OLD.recipient
    THEN RAISE(ABORT,'Delivery identity is immutable')
    ELSE RAISE(ABORT,'Delivery acknowledgement is immutable') END;
END;

CREATE TRIGGER deliveries_no_delete BEFORE DELETE ON deliveries BEGIN
  SELECT RAISE(ABORT,'Delivery recipients and acknowledgements are retained');
END;

CREATE TRIGGER deliveries_no_replace BEFORE INSERT ON deliveries
WHEN EXISTS(SELECT 1 FROM deliveries WHERE message=NEW.message AND recipient=NEW.recipient) BEGIN
  SELECT RAISE(ABORT,'Delivery identity is immutable; update its existing state');
END;

CREATE TRIGGER dispatches_immutable BEFORE UPDATE ON dispatches
WHEN NEW.message IS NOT OLD.message OR NEW.recipient IS NOT OLD.recipient
  OR (OLD.state='submitted' AND (NEW.token IS NOT OLD.token OR NEW.transport IS NOT OLD.transport
    OR NEW.state IS NOT OLD.state OR NEW.attemptedAt IS NOT OLD.attemptedAt
    OR NEW.submittedAt IS NOT OLD.submittedAt OR NEW.error IS NOT OLD.error)) BEGIN
  SELECT CASE WHEN NEW.message IS NOT OLD.message OR NEW.recipient IS NOT OLD.recipient
    THEN RAISE(ABORT,'Dispatch identity is immutable')
    ELSE RAISE(ABORT,'Submitted dispatch receipts are immutable') END;
END;

CREATE TRIGGER dispatches_no_delete BEFORE DELETE ON dispatches BEGIN
  SELECT RAISE(ABORT,'Dispatch receipts are retained; inspect before explicit retry');
END;

CREATE TRIGGER dispatches_stage_requires_ready BEFORE INSERT ON dispatches
WHEN EXISTS(SELECT 1 FROM dispatches WHERE message=NEW.message AND recipient=NEW.recipient AND state<>'ready') BEGIN
  SELECT RAISE(ABORT,'An existing dispatch must be ready before staging another attempt');
END;

CREATE INDEX leases_scope ON leases(workspace, expiresAt);

CREATE INDEX deliveries_inbox ON deliveries(recipient, acknowledgedAt, message);

CREATE INDEX records_from ON records(path,"from",id);
CREATE INDEX records_to ON records(path,"to",id);
CREATE INDEX records_type ON records(path,type,id);
CREATE UNIQUE INDEX records_document_name ON records(path,type,key) WHERE type='document';
CREATE INDEX records_time ON records(path,timestamp,id);
CREATE INDEX records_branch ON records(path,branch,type,id);
CREATE INDEX records_entity ON records(type,entityId,id);
CREATE INDEX records_dispatch ON records(path,"from",entityId,id) WHERE type GLOB 'dispatch.*';
CREATE VIRTUAL TABLE records_search USING fts5(text, tokenize='unicode61');

CREATE INDEX dispatches_state ON dispatches(recipient,state,message);

CREATE INDEX messages_conversation ON messages(contextId,id) WHERE contextId IS NOT NULL;

CREATE INDEX messages_reply ON messages(replyTo,id) WHERE replyTo IS NOT NULL;

CREATE INDEX leases_path ON leases(workspace,pathKey);

CREATE INDEX leases_owner ON leases(owner);

CREATE INDEX lease_waits_order ON lease_waits(workspace,id);

CREATE INDEX sessions_scope ON sessions(workspace,expiresAt);

CREATE INDEX sessions_host ON sessions(workspace,vendorSession) WHERE vendorSession IS NOT NULL;

CREATE INDEX subscriptions_topic ON subscriptions(topic);

CREATE TRIGGER records_no_update BEFORE UPDATE ON records BEGIN
  SELECT RAISE(ABORT,'Records are append-only');
END;

CREATE TRIGGER records_no_delete BEFORE DELETE ON records BEGIN
  SELECT RAISE(ABORT,'Records are append-only');
END;

-- REPLACE can bypass DELETE triggers when recursive_triggers is off; refuse conflicts before insertion.
CREATE TRIGGER records_no_replace BEFORE INSERT ON records
WHEN EXISTS(SELECT 1 FROM records WHERE id=NEW.id OR ("from"=NEW."from" AND type=NEW.type AND key=NEW.key)
  OR (NEW.type='document' AND type='document' AND path=NEW.path AND key=NEW.key)) BEGIN
  SELECT RAISE(ABORT,'Records are append-only; duplicate ID, retry key or document name');
END;

CREATE TRIGGER message_immutable BEFORE UPDATE ON messages
WHEN NEW.id IS NOT OLD.id OR NEW.sender IS NOT OLD.sender OR NEW.target IS NOT OLD.target OR NEW.topic IS NOT OLD.topic
  OR NEW.parts IS NOT OLD.parts OR NEW.key IS NOT OLD.key OR NEW.ttlMs IS NOT OLD.ttlMs OR NEW.replyRequired IS NOT OLD.replyRequired
  OR NEW.outcome IS NOT OLD.outcome OR NEW.reasoning IS NOT OLD.reasoning OR NEW.wake IS NOT OLD.wake
  OR NEW.contextId IS NOT OLD.contextId OR NEW.replyTo IS NOT OLD.replyTo BEGIN
  SELECT CASE WHEN NEW.reasoning IS NOT OLD.reasoning THEN RAISE(ABORT,'reasoning is immutable; create a new message or lease')
    WHEN NEW.wake IS NOT OLD.wake THEN RAISE(ABORT,'wake is immutable; create a new message')
    WHEN NEW.contextId IS NOT OLD.contextId OR NEW.replyTo IS NOT OLD.replyTo THEN RAISE(ABORT,'Message correlation is immutable')
    ELSE RAISE(ABORT,'Message content is immutable') END;
END;

CREATE TRIGGER messages_no_delete BEFORE DELETE ON messages BEGIN
  SELECT RAISE(ABORT,'Message bodies and idempotency keys are retained');
END;

CREATE TRIGGER messages_no_replace BEFORE INSERT ON messages
WHEN EXISTS(SELECT 1 FROM messages WHERE id=NEW.id OR (sender=NEW.sender AND key=NEW.key)) BEGIN
  SELECT RAISE(ABORT,'Retained messages are immutable; duplicate ID or sender key');
END;

CREATE TRIGGER record_delivery_insert AFTER INSERT ON deliveries BEGIN
  INSERT INTO records(path,"from","to",type,timestamp,branch,data,entityId,key) VALUES((SELECT workspace FROM sessions WHERE id=NEW.recipient),NEW.recipient,(SELECT sender FROM messages WHERE id=NEW.message),'delivery.created',CAST(unixepoch('subsec')*1000 AS INTEGER),(SELECT branch FROM sessions WHERE id=NEW.recipient),json_set('{}','$.messageId',NEW.message),CAST(NEW.message AS TEXT),NULL);
END;

CREATE TRIGGER record_delivery_ack AFTER UPDATE OF acknowledgedAt ON deliveries
WHEN OLD.acknowledgedAt IS NULL AND NEW.acknowledgedAt IS NOT NULL BEGIN
  INSERT INTO records(path,"from","to",type,timestamp,branch,data,entityId,key) VALUES((SELECT workspace FROM sessions WHERE id=NEW.recipient),NEW.recipient,(SELECT sender FROM messages WHERE id=NEW.message),'delivery.acknowledged',NEW.acknowledgedAt,(SELECT branch FROM sessions WHERE id=NEW.recipient),json_set('{}','$.messageId',NEW.message),CAST(NEW.message AS TEXT),NULL);
END;

CREATE TRIGGER record_subscription_insert AFTER INSERT ON subscriptions BEGIN
  INSERT INTO records(path,"from","to",type,timestamp,branch,data,entityId,key) VALUES((SELECT workspace FROM sessions WHERE id=NEW.session),NEW.session,NULL,'subscription.added',CAST(unixepoch('subsec')*1000 AS INTEGER),(SELECT branch FROM sessions WHERE id=NEW.session),json_object('topic',NEW.topic),NULL,NULL);
END;

CREATE TRIGGER record_subscription_delete AFTER DELETE ON subscriptions BEGIN
  INSERT INTO records(path,"from","to",type,timestamp,branch,data,entityId,key) VALUES((SELECT workspace FROM sessions WHERE id=OLD.session),OLD.session,NULL,'subscription.removed',CAST(unixepoch('subsec')*1000 AS INTEGER),(SELECT branch FROM sessions WHERE id=OLD.session),json_object('topic',OLD.topic),NULL,NULL);
END;

CREATE TRIGGER record_dispatch_insert AFTER INSERT ON dispatches BEGIN
  INSERT INTO records(path,"from","to",type,timestamp,branch,data,entityId,key) VALUES((SELECT workspace FROM sessions WHERE id=NEW.recipient),NEW.recipient,(SELECT sender FROM messages WHERE id=NEW.message),'dispatch.'||NEW.state,NEW.attemptedAt,(SELECT branch FROM sessions WHERE id=NEW.recipient),json_set(json_patch(json_object('token',NEW.token,'transport',NEW.transport),json_object('error',NEW.error)),'$.messageId',NEW.message),CAST(NEW.message AS TEXT),NULL);
END;

CREATE TRIGGER record_dispatch_update AFTER UPDATE ON dispatches BEGIN
  INSERT INTO records(path,"from","to",type,timestamp,branch,data,entityId,key) VALUES((SELECT workspace FROM sessions WHERE id=NEW.recipient),NEW.recipient,(SELECT sender FROM messages WHERE id=NEW.message),'dispatch.'||NEW.state,CAST(unixepoch('subsec')*1000 AS INTEGER),(SELECT branch FROM sessions WHERE id=NEW.recipient),json_set(json_object('token',NEW.token,'transport',NEW.transport,'error',NEW.error),'$.messageId',NEW.message),CAST(NEW.message AS TEXT),NULL);
END;

CREATE TRIGGER messages_reasoning_required BEFORE INSERT ON messages
WHEN NOT coalesce(typeof(NEW.reasoning)='text' AND length(trim(NEW.reasoning,char(9,10,11,12,13,32,133,160,5760,8192,8193,8194,8195,8196,8197,8198,8199,8200,8201,8202,8232,8233,8239,8287,12288)))>0 AND length(CAST(NEW.reasoning AS BLOB))<=512,0) BEGIN
  SELECT RAISE(ABORT,'reasoning is required (nonblank, at most 512 UTF-8 bytes)');
END;

CREATE TRIGGER leases_reasoning_required BEFORE INSERT ON leases
WHEN NOT coalesce(typeof(NEW.reasoning)='text' AND length(trim(NEW.reasoning,char(9,10,11,12,13,32,133,160,5760,8192,8193,8194,8195,8196,8197,8198,8199,8200,8201,8202,8232,8233,8239,8287,12288)))>0 AND length(CAST(NEW.reasoning AS BLOB))<=512,0) BEGIN
  SELECT RAISE(ABORT,'reasoning is required (nonblank, at most 512 UTF-8 bytes)');
END;

CREATE TRIGGER record_lease_insert AFTER INSERT ON leases BEGIN
  INSERT INTO records(path,"from","to",type,timestamp,branch,data,entityId,key) VALUES((SELECT workspace FROM sessions WHERE id=NEW.owner),NEW.owner,NULL,'lease.acquired',CAST(unixepoch('subsec')*1000 AS INTEGER),(SELECT branch FROM sessions WHERE id=NEW.owner),json_set(json_object('path',NEW.path,'kind',NEW.kind,'expiresAt',NEW.expiresAt,'reasoning',NEW.reasoning),'$.leaseId',CAST(CAST(NEW.id AS TEXT) AS INTEGER)),CAST(NEW.id AS TEXT),NULL);
END;

CREATE TRIGGER messages_reply_visible BEFORE INSERT ON messages
WHEN NEW.replyTo IS NOT NULL AND NOT EXISTS (
  SELECT 1 FROM messages parent JOIN sessions author ON author.id=parent.sender
  JOIN sessions sender ON sender.id=NEW.sender
  WHERE parent.id=NEW.replyTo AND (SELECT coordinationScope FROM workspaces WHERE workspace=author.workspace)=(SELECT coordinationScope FROM workspaces WHERE workspace=sender.workspace)
    AND (parent.sender=NEW.sender OR EXISTS (SELECT 1 FROM deliveries d WHERE d.message=parent.id AND d.recipient=NEW.sender))
    AND NEW.contextId IS parent.contextId
) BEGIN
  SELECT RAISE(ABORT,'Reply requires a visible parent in this repository and its contextId');
END;

CREATE TRIGGER messages_reply_policy BEFORE INSERT ON messages
WHEN NEW.replyTo IS NOT NULL AND (NEW.replyRequired<>0 OR EXISTS (
  SELECT 1 FROM messages WHERE id=NEW.replyTo AND replyRequired=0
)) BEGIN
  SELECT RAISE(ABORT,'Informational messages accept no replies; start a new request for new work');
END;

CREATE TRIGGER completion_requires_answer BEFORE UPDATE OF acknowledgedAt ON deliveries
WHEN OLD.acknowledgedAt IS NULL AND NEW.acknowledgedAt IS NOT NULL
AND EXISTS (SELECT 1 FROM messages WHERE id=OLD.message AND replyRequired=1)
AND NOT EXISTS (
  SELECT 1 FROM messages WHERE sender=OLD.recipient AND replyTo=OLD.message
    AND key='complete:'||OLD.message AND replyRequired=0
) BEGIN
  SELECT RAISE(ABORT,'Required answer missing; complete with message and reply, or leave unfinished work pending');
END;

CREATE TRIGGER record_attachment_insert AFTER INSERT ON attachments BEGIN
  INSERT INTO records(path,"from","to",type,timestamp,branch,data,entityId,key) VALUES((SELECT workspace FROM sessions WHERE id=NEW.session),NEW.session,NULL,'attachment.created',NEW.updatedAt,(SELECT branch FROM sessions WHERE id=NEW.session),json_object('transport',NEW.transport,'endpoint',NEW.endpoint),NULL,NULL);
END;

CREATE TRIGGER record_attachment_update AFTER UPDATE ON attachments BEGIN
  INSERT INTO records(path,"from","to",type,timestamp,branch,data,entityId,key) VALUES((SELECT workspace FROM sessions WHERE id=NEW.session),NEW.session,NULL,'attachment.updated',NEW.updatedAt,(SELECT branch FROM sessions WHERE id=NEW.session),json_object('transport',NEW.transport,'endpoint',NEW.endpoint),NULL,NULL);
END;

CREATE TRIGGER leases_path_key_required BEFORE INSERT ON leases
WHEN typeof(NEW.pathKey)<>'text' OR substr(NEW.pathKey,1,1)<>'/' BEGIN
  SELECT RAISE(ABORT,'pathKey is required: "/" + NFD(casefold(NFD(component))) per path component');
END;

CREATE TRIGGER leases_immutable BEFORE UPDATE OF id,workspace,path,kind,owner,pathKey,acquiredAt,reasoning ON leases
WHEN NEW.id IS NOT OLD.id OR NEW.workspace IS NOT OLD.workspace OR NEW.path IS NOT OLD.path OR NEW.kind IS NOT OLD.kind
  OR NEW.owner IS NOT OLD.owner OR NEW.pathKey IS NOT OLD.pathKey OR NEW.acquiredAt IS NOT OLD.acquiredAt OR NEW.reasoning IS NOT OLD.reasoning BEGIN
  SELECT CASE WHEN NEW.reasoning IS NOT OLD.reasoning THEN RAISE(ABORT,'reasoning is immutable; create a new message or lease')
    ELSE RAISE(ABORT,'Lease scope is immutable; acquire a new lease') END;
END;

CREATE TRIGGER leases_no_replace BEFORE INSERT ON leases
WHEN EXISTS(SELECT 1 FROM leases WHERE id=NEW.id) BEGIN
  SELECT RAISE(ABORT,'Lease identity is immutable; acquire a new lease');
END;

CREATE TRIGGER record_session_update AFTER UPDATE ON sessions
WHEN NEW.branch IS NOT OLD.branch OR NEW.name IS NOT OLD.name OR NEW.vendorSession IS NOT OLD.vendorSession OR NEW.expiresAt<OLD.expiresAt
  OR (OLD.expiresAt<=CAST(unixepoch('subsec')*1000 AS INTEGER) AND NEW.expiresAt>OLD.expiresAt) BEGIN
  INSERT INTO records(path,"from","to",type,timestamp,branch,data,entityId,key) VALUES((SELECT workspace FROM sessions WHERE id=NEW.id),NEW.id,NULL,CASE WHEN NEW.expiresAt<OLD.expiresAt AND NEW.expiresAt<=CAST(unixepoch('subsec')*1000 AS INTEGER) THEN 'coordinate.out' ELSE 'coordinate.update' END,CAST(unixepoch('subsec')*1000 AS INTEGER),(SELECT branch FROM sessions WHERE id=NEW.id),json_patch('{}',json_object('name',NEW.name,'vendor',NEW.vendor,'vendorSession',NEW.vendorSession,'task',NEW.task,'status',NEW.status,'expiresAt',NEW.expiresAt)),NEW.id,NULL);
END;

CREATE TRIGGER record_message_insert AFTER INSERT ON messages BEGIN
  INSERT INTO records(path,"from","to",type,timestamp,branch,data,entityId,key) VALUES((SELECT workspace FROM sessions WHERE id=NEW.sender),NEW.sender,CASE WHEN NEW.topic IS NULL THEN NEW.target ELSE 'topic:'||NEW.topic END,'message',CAST(unixepoch('subsec')*1000 AS INTEGER),(SELECT branch FROM sessions WHERE id=NEW.sender),json_object('messageId',NEW.id),CAST(NEW.id AS TEXT),NULL);
END;

CREATE TRIGGER record_lease_update AFTER UPDATE OF expiresAt ON leases
WHEN NEW.expiresAt IS NOT OLD.expiresAt BEGIN
  INSERT INTO records(path,"from","to",type,timestamp,branch,data,entityId,key) VALUES((SELECT workspace FROM sessions WHERE id=NEW.owner),NEW.owner,NULL,'lease.renewed',CAST(unixepoch('subsec')*1000 AS INTEGER),(SELECT branch FROM sessions WHERE id=NEW.owner),json_set(json_object('path',NEW.path,'kind',NEW.kind,'expiresAt',NEW.expiresAt,'reasoning',NEW.reasoning),'$.leaseId',CAST(CAST(NEW.id AS TEXT) AS INTEGER)),CAST(NEW.id AS TEXT),NULL);
END;

CREATE TRIGGER record_lease_delete AFTER DELETE ON leases BEGIN
  INSERT INTO records(path,"from","to",type,timestamp,branch,data,entityId,key) VALUES((SELECT workspace FROM sessions WHERE id=OLD.owner),OLD.owner,NULL,'lease.removed',CAST(unixepoch('subsec')*1000 AS INTEGER),(SELECT branch FROM sessions WHERE id=OLD.owner),json_set(json_object('path',OLD.path,'kind',OLD.kind,'expiresAt',OLD.expiresAt,'reasoning',OLD.reasoning),'$.leaseId',CAST(CAST(OLD.id AS TEXT) AS INTEGER)),CAST(OLD.id AS TEXT),NULL);
END;

CREATE TRIGGER record_session_insert AFTER INSERT ON sessions BEGIN
  INSERT INTO records(path,"from","to",type,timestamp,branch,data,entityId,key) VALUES((SELECT workspace FROM sessions WHERE id=NEW.id),NEW.id,NULL,'coordinate.in',CAST(unixepoch('subsec')*1000 AS INTEGER),(SELECT branch FROM sessions WHERE id=NEW.id),json_patch('{}',json_object('name',NEW.name,'vendor',NEW.vendor,'vendorSession',NEW.vendorSession,
      'task',NEW.task,'status',NEW.status,'expiresAt',NEW.expiresAt)),NEW.id,NULL);
END;

CREATE TRIGGER record_session_profile AFTER UPDATE OF task,status ON sessions
WHEN NEW.task IS NOT OLD.task OR NEW.status IS NOT OLD.status BEGIN
  INSERT INTO records(path,"from","to",type,timestamp,branch,data,entityId,key) VALUES((SELECT workspace FROM sessions WHERE id=NEW.id),NEW.id,NULL,'coordinate.profile',CAST(unixepoch('subsec')*1000 AS INTEGER),(SELECT branch FROM sessions WHERE id=NEW.id),json_patch('{}',json_object('name',NEW.name,'vendor',NEW.vendor,'vendorSession',NEW.vendorSession,'task',NEW.task,'status',NEW.status,'expiresAt',NEW.expiresAt)),NEW.id,NULL);
END;

CREATE TRIGGER session_directory_insert AFTER INSERT ON sessions BEGIN
  INSERT INTO peer_revisions SELECT coordinationScope,1 FROM workspaces WHERE workspace=NEW.workspace
  ON CONFLICT(coordinationScope) DO UPDATE SET revision=revision+1;
END;

CREATE TRIGGER session_directory_update AFTER UPDATE OF name,task,status,vendorSession,branch,expiresAt ON sessions
WHEN NEW.name IS NOT OLD.name OR NEW.task IS NOT OLD.task OR NEW.status IS NOT OLD.status
  OR NEW.vendorSession IS NOT OLD.vendorSession OR NEW.branch IS NOT OLD.branch OR NEW.expiresAt<OLD.expiresAt
  OR (OLD.expiresAt<=CAST(unixepoch('subsec')*1000 AS INTEGER) AND NEW.expiresAt>OLD.expiresAt) BEGIN
  UPDATE peer_revisions SET revision=revision+1 WHERE coordinationScope=(SELECT coordinationScope FROM workspaces WHERE workspace=NEW.workspace);
END;

CREATE TRIGGER session_directory_delete AFTER DELETE ON sessions BEGIN
  UPDATE peer_revisions SET revision=revision+1 WHERE coordinationScope=(SELECT coordinationScope FROM workspaces WHERE workspace=OLD.workspace);
END;

CREATE TRIGGER records_scope BEFORE INSERT ON records
WHEN NOT EXISTS(SELECT 1 FROM sessions WHERE id=NEW."from" AND workspace=NEW.path) BEGIN
  SELECT RAISE(ABORT,'Record path must match its author workspace');
END;

CREATE TRIGGER records_index AFTER INSERT ON records BEGIN
  INSERT INTO records_search(rowid,text) VALUES(NEW.id,
    CASE WHEN NEW.type='message' THEN (SELECT data FROM message_payload WHERE id=CAST(NEW.entityId AS INTEGER)) ELSE NEW.data END);
END;
