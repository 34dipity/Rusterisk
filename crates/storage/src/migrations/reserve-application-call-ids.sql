CREATE TABLE application_calls (
    application TEXT NOT NULL,
    call_id TEXT NOT NULL,
    PRIMARY KEY (application, call_id)
) WITHOUT ROWID;
