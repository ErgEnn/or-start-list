-- Written by hand: drizzle-kit does not manage sequences, functions or triggers.
-- Every table that tablets download gets its `rev` from one sequence, on every real change.
CREATE SEQUENCE sync_rev;
--> statement-breakpoint
CREATE FUNCTION bump_rev() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  -- Held until commit, so revisions become visible in the order they were assigned.
  -- writeTx() takes it before any row lock; here it is a safety net and returns at once.
  PERFORM pg_advisory_xact_lock(4711);
  NEW.rev := nextval('sync_rev');
  NEW.updated_at := now();
  RETURN NEW;
END $$;
--> statement-breakpoint
CREATE FUNCTION forbid_delete() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  RAISE EXCEPTION 'rows of % are never deleted, tablets would not hear of it; set deleted_at instead', TG_TABLE_NAME;
END $$;
--> statement-breakpoint
DO $$
DECLARE t text;
BEGIN
  FOREACH t IN ARRAY ARRAY[
    'competitors', 'competitor_corrections', 'events', 'courses', 'competition_groups',
    'payment_groups', 'payment_group_members', 'vouchers', 'map_preferences', 'reserved_codes',
    'info_pages', 'registrations'
  ] LOOP
    EXECUTE format('CREATE TRIGGER %I BEFORE INSERT ON %I FOR EACH ROW EXECUTE FUNCTION bump_rev()', t || '_rev_ins', t);
    -- the WHEN clause makes an update that changes nothing send nothing
    EXECUTE format('CREATE TRIGGER %I BEFORE UPDATE ON %I FOR EACH ROW WHEN (OLD.* IS DISTINCT FROM NEW.*) EXECUTE FUNCTION bump_rev()', t || '_rev_upd', t);
    EXECUTE format('CREATE TRIGGER %I BEFORE DELETE ON %I FOR EACH ROW EXECUTE FUNCTION forbid_delete()', t || '_no_delete', t);
  END LOOP;
END $$;
--> statement-breakpoint
INSERT INTO sync_meta DEFAULT VALUES;
