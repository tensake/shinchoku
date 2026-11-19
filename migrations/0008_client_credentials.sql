ALTER TABLE accounts
    ADD COLUMN client_salt TEXT,
    ADD COLUMN log_key_nonce TEXT,
    ADD COLUMN wrapped_log_key TEXT,
    ADD CONSTRAINT client_credentials_complete CHECK (
        (client_salt IS NULL AND log_key_nonce IS NULL AND wrapped_log_key IS NULL) OR
        (client_salt IS NOT NULL AND log_key_nonce IS NOT NULL AND wrapped_log_key IS NOT NULL)
    );
