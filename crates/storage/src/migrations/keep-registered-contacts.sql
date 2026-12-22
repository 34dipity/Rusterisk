CREATE TABLE registered_contacts (
    transport TEXT NOT NULL,
    address TEXT NOT NULL,
    username TEXT NOT NULL,
    position INTEGER NOT NULL CHECK (position >= 0),
    contact TEXT NOT NULL,
    peer TEXT NOT NULL,
    expires_at INTEGER NOT NULL,
    call_id TEXT NOT NULL,
    sequence INTEGER NOT NULL CHECK (sequence BETWEEN 0 AND 4294967295),
    PRIMARY KEY (transport, address, position)
) WITHOUT ROWID;
