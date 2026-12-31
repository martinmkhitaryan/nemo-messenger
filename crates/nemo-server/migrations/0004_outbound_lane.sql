-- Copies for one group member must arrive in order. NULL: order is free.
ALTER TABLE outbound ADD COLUMN IF NOT EXISTS lane BYTEA;
