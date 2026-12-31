-- #6: record the founder's member credential_id so the server can restrict who
-- may mark another member's fan-out not-live (a RemoveBundle). Set at group
-- creation; only this credential, or a member removing itself, may do so.
ALTER TABLE groups ADD COLUMN founder_cred BYTEA NOT NULL;
