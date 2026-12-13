CREATE TABLE phone_realm (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    identifier BLOB NOT NULL CHECK (typeof(identifier) = 'blob' AND length(identifier) = 16)
);
INSERT INTO phone_realm (singleton, identifier) VALUES (1, randomblob(16));
