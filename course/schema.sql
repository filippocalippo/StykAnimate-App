-- One database and one private bucket per course. No public registration.
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS accounts (id TEXT PRIMARY KEY, login TEXT COLLATE NOCASE UNIQUE NOT NULL, label TEXT NOT NULL, role TEXT NOT NULL CHECK(role IN ('teacher','student')), team TEXT NOT NULL DEFAULT '', active INTEGER NOT NULL DEFAULT 1, generation INTEGER NOT NULL DEFAULT 0, salt TEXT NOT NULL, digest TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS sessions (key TEXT PRIMARY KEY, uid TEXT NOT NULL REFERENCES accounts(id), generation INTEGER NOT NULL, expires INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS session_expiry ON sessions(expires);
CREATE TABLE IF NOT EXISTS attempts (key TEXT PRIMARY KEY, attempts INTEGER NOT NULL, expires INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS projects (id TEXT PRIMARY KEY, owner TEXT NOT NULL REFERENCES accounts(id), name TEXT NOT NULL, team TEXT NOT NULL DEFAULT '', shared INTEGER NOT NULL DEFAULT 0, head INTEGER NOT NULL DEFAULT 0, submitted INTEGER, source TEXT, note TEXT, archived INTEGER NOT NULL DEFAULT 0, updated INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS personal ON projects(owner,updated DESC);
CREATE INDEX IF NOT EXISTS shared ON projects(shared,archived);
CREATE INDEX IF NOT EXISTS teams ON projects(team,archived);
CREATE UNIQUE INDEX IF NOT EXISTS lesson ON projects(owner,source) WHERE source IS NOT NULL AND team='' AND archived=0;
CREATE TABLE IF NOT EXISTS versions (project TEXT NOT NULL REFERENCES projects(id), v INTEGER NOT NULL, key TEXT NOT NULL, bytes INTEGER NOT NULL CHECK(bytes>0), writer TEXT NOT NULL REFERENCES accounts(id), created INTEGER NOT NULL, PRIMARY KEY(project,v));
CREATE INDEX IF NOT EXISTS object_lookup ON versions(key);

-- File-first workspace. Idempotent upgrades preserve old single-team rosters.
CREATE TABLE IF NOT EXISTS course_groups (name TEXT PRIMARY KEY, revision INTEGER NOT NULL DEFAULT 1);
CREATE TABLE IF NOT EXISTS memberships (team TEXT NOT NULL REFERENCES course_groups(name), uid TEXT NOT NULL REFERENCES accounts(id), PRIMARY KEY(team,uid));
CREATE INDEX IF NOT EXISTS membership_user ON memberships(uid);
INSERT OR IGNORE INTO course_groups(name) SELECT team FROM accounts WHERE team<>'';
INSERT OR IGNORE INTO course_groups(name) SELECT team FROM projects WHERE team<>'';
INSERT OR IGNORE INTO memberships(team,uid) SELECT team,id FROM accounts WHERE team<>'';
CREATE TABLE IF NOT EXISTS file_notes (id INTEGER PRIMARY KEY AUTOINCREMENT, project TEXT NOT NULL, v INTEGER NOT NULL, author TEXT NOT NULL REFERENCES accounts(id), body TEXT NOT NULL, created INTEGER NOT NULL, FOREIGN KEY(project,v) REFERENCES versions(project,v));
CREATE INDEX IF NOT EXISTS notes_by_file ON file_notes(project,id DESC);
CREATE TABLE IF NOT EXISTS file_previews (project TEXT PRIMARY KEY REFERENCES projects(id), v INTEGER NOT NULL, jpeg BLOB NOT NULL CHECK(length(jpeg)<=49152));

-- Existing accounts keep their passwords on upgrade. Only new students and
-- explicit teacher resets get setup-only access until choosing a private secret.
CREATE TABLE IF NOT EXISTS temporary_logins (uid TEXT PRIMARY KEY REFERENCES accounts(id));
CREATE TABLE IF NOT EXISTS password_setups (key TEXT PRIMARY KEY, uid TEXT NOT NULL REFERENCES accounts(id), generation INTEGER NOT NULL, expires INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS setup_expiry ON password_setups(expires);
CREATE INDEX IF NOT EXISTS setup_user ON password_setups(uid);
CREATE TRIGGER IF NOT EXISTS require_first_password AFTER INSERT ON accounts WHEN NEW.role='student' BEGIN INSERT INTO temporary_logins(uid) VALUES(NEW.id); END;

-- Append-only reservations prevent renumbering on retries or overlapping batches.
CREATE TABLE IF NOT EXISTS student_batches (batch TEXT PRIMARY KEY, teacher TEXT NOT NULL REFERENCES accounts(id), first_no INTEGER NOT NULL UNIQUE CHECK(first_no>=1), amount INTEGER NOT NULL CHECK(amount BETWEEN 1 AND 50), created INTEGER NOT NULL);

-- Retirement uses opaque job/account ids, no email, name, password or file contents.
CREATE TABLE IF NOT EXISTS student_deletions (id TEXT PRIMARY KEY, job TEXT UNIQUE NOT NULL, number INTEGER, requested INTEGER NOT NULL, completed INTEGER);
CREATE INDEX IF NOT EXISTS retired_numbers ON student_deletions(number);
CREATE TABLE IF NOT EXISTS deletion_objects (job TEXT NOT NULL REFERENCES student_deletions(job), key TEXT NOT NULL, PRIMARY KEY(job,key));
CREATE TABLE IF NOT EXISTS anonymous_credits (project TEXT NOT NULL REFERENCES projects(id), v INTEGER NOT NULL, PRIMARY KEY(project,v));
CREATE INDEX IF NOT EXISTS version_author ON versions(writer);
CREATE INDEX IF NOT EXISTS user_sessions ON sessions(uid);

-- Fail closed before a billable R2 operation. Count each physical key once,
-- including uploads that never returned a definitive result. Reapplying this
-- migration is safe and does not reset the cumulative request counter.
CREATE TABLE IF NOT EXISTS object_budget (id INTEGER PRIMARY KEY CHECK(id=1), bytes INTEGER NOT NULL CHECK(bytes>=0), requests INTEGER NOT NULL CHECK(requests>=0));
INSERT OR IGNORE INTO object_budget(id,bytes,requests) VALUES(1,0,0);
CREATE TABLE IF NOT EXISTS object_reservations (key TEXT PRIMARY KEY, bytes INTEGER NOT NULL CHECK(bytes>0));
CREATE TRIGGER IF NOT EXISTS object_reserved AFTER INSERT ON object_reservations BEGIN UPDATE object_budget SET bytes=bytes+NEW.bytes,requests=requests+2 WHERE id=1; END;
CREATE TRIGGER IF NOT EXISTS object_released AFTER DELETE ON object_reservations BEGIN UPDATE object_budget SET bytes=bytes-OLD.bytes WHERE id=1; END;
INSERT OR IGNORE INTO object_reservations(key,bytes) SELECT key,max(bytes) FROM versions GROUP BY key;

-- Incremental usage avoids scanning the entire version history on every save.
CREATE INDEX IF NOT EXISTS newest ON projects(updated DESC,id DESC);
CREATE TABLE IF NOT EXISTS course_usage (id INTEGER PRIMARY KEY CHECK(id=1), bytes INTEGER NOT NULL);
INSERT OR REPLACE INTO course_usage(id,bytes) SELECT 1,coalesce(sum(bytes),0) FROM versions;
CREATE TRIGGER IF NOT EXISTS count_saved AFTER INSERT ON versions BEGIN UPDATE course_usage SET bytes=bytes+NEW.bytes WHERE id=1; END;
CREATE TRIGGER IF NOT EXISTS count_removed AFTER DELETE ON versions BEGIN UPDATE course_usage SET bytes=bytes-OLD.bytes WHERE id=1; END;
