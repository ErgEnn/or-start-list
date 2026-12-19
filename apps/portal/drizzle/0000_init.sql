CREATE TABLE "admin_users" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"username" text NOT NULL,
	"password_hash" text NOT NULL,
	"password_salt" text NOT NULL,
	"display_name" text NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "admin_users_username_unique" UNIQUE("username")
);
--> statement-breakpoint
CREATE TABLE "audit_log" (
	"id" integer PRIMARY KEY GENERATED ALWAYS AS IDENTITY (sequence name "audit_log_id_seq" INCREMENT BY 1 MINVALUE 1 MAXVALUE 2147483647 START WITH 1 CACHE 1),
	"actor_type" text NOT NULL,
	"actor_id" text NOT NULL,
	"action" text NOT NULL,
	"payload" jsonb DEFAULT '{}'::jsonb NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
CREATE TABLE "competition_groups" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"name" text NOT NULL,
	"gender" text,
	"min_birth_year" integer,
	"max_birth_year" integer,
	"price_cents" integer NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	"rev" bigint DEFAULT 0 NOT NULL,
	"deleted_at" timestamp with time zone,
	CONSTRAINT "competition_groups_rev_unique" UNIQUE("rev"),
	CONSTRAINT "competition_groups_gender_check" CHECK ("competition_groups"."gender" in ('male', 'female'))
);
--> statement-breakpoint
CREATE TABLE "competitor_corrections" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"eol_code" text NOT NULL,
	"field" text NOT NULL,
	"value" text NOT NULL,
	"source_value_before" text,
	"status" text DEFAULT 'open' NOT NULL,
	"corrected_at" timestamp with time zone NOT NULL,
	"device_id" uuid,
	"device_event_position" bigint,
	"resolved_at" timestamp with time zone,
	"resolved_by" text,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	"rev" bigint DEFAULT 0 NOT NULL,
	CONSTRAINT "competitor_corrections_rev_unique" UNIQUE("rev"),
	CONSTRAINT "competitor_corrections_code_field_unique" UNIQUE("eol_code","field"),
	CONSTRAINT "competitor_corrections_field_check" CHECK ("competitor_corrections"."field" in ('gender', 'birth')),
	CONSTRAINT "competitor_corrections_status_check" CHECK ("competitor_corrections"."status" in ('open', 'resolved', 'dismissed'))
);
--> statement-breakpoint
CREATE TABLE "competitors" (
	"eol_code" text PRIMARY KEY NOT NULL,
	"first_name" text DEFAULT '' NOT NULL,
	"last_name" text DEFAULT '' NOT NULL,
	"gender" text,
	"birth_date" date,
	"club" text DEFAULT '' NOT NULL,
	"si_cards" text[] DEFAULT '{}'::text[] NOT NULL,
	"source_first_seen_at" timestamp with time zone,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	"rev" bigint DEFAULT 0 NOT NULL,
	"deleted_at" timestamp with time zone,
	CONSTRAINT "competitors_rev_unique" UNIQUE("rev"),
	CONSTRAINT "competitors_gender_check" CHECK ("competitors"."gender" in ('male', 'female'))
);
--> statement-breakpoint
CREATE TABLE "courses" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"event_id" uuid NOT NULL,
	"name" text NOT NULL,
	"length_m" integer,
	"points" integer,
	"sort_order" integer DEFAULT 0 NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	"rev" bigint DEFAULT 0 NOT NULL,
	"deleted_at" timestamp with time zone,
	CONSTRAINT "courses_rev_unique" UNIQUE("rev")
);
--> statement-breakpoint
CREATE TABLE "device_events" (
	"position" bigint PRIMARY KEY GENERATED ALWAYS AS IDENTITY (sequence name "device_events_position_seq" INCREMENT BY 1 MINVALUE 1 MAXVALUE 9223372036854775807 START WITH 1 CACHE 1),
	"stream_id" uuid NOT NULL,
	"seq" bigint NOT NULL,
	"id" uuid NOT NULL,
	"device_id" uuid NOT NULL,
	"type" text NOT NULL,
	"payload" jsonb NOT NULL,
	"at_ms" bigint NOT NULL,
	"received_at" timestamp with time zone DEFAULT now() NOT NULL,
	"apply_status" text DEFAULT 'pending' NOT NULL,
	"apply_note" text,
	CONSTRAINT "device_events_stream_seq_unique" UNIQUE("stream_id","seq"),
	CONSTRAINT "device_events_apply_status_check" CHECK ("device_events"."apply_status" in ('pending', 'applied', 'skipped', 'failed', 'duplicate'))
);
--> statement-breakpoint
CREATE TABLE "device_streams" (
	"stream_id" uuid PRIMARY KEY NOT NULL,
	"device_id" uuid NOT NULL,
	"head_seq" bigint DEFAULT 0 NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL
);
--> statement-breakpoint
CREATE TABLE "devices" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"name" text NOT NULL,
	"status" text DEFAULT 'pending' NOT NULL,
	"pairing_code_hash" text,
	"pairing_expires_at" timestamp with time zone,
	"token_hash" text,
	"paired_at" timestamp with time zone,
	"created_by" uuid,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"last_seen_at" timestamp with time zone,
	"app_version" text,
	"platform" text,
	"last_error" text,
	"pending_count" integer,
	CONSTRAINT "devices_name_unique" UNIQUE("name"),
	CONSTRAINT "devices_pairing_code_hash_unique" UNIQUE("pairing_code_hash"),
	CONSTRAINT "devices_token_hash_unique" UNIQUE("token_hash"),
	CONSTRAINT "devices_status_check" CHECK ("devices"."status" in ('pending', 'active', 'revoked'))
);
--> statement-breakpoint
CREATE TABLE "events" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"name" text NOT NULL,
	"event_date" date NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	"rev" bigint DEFAULT 0 NOT NULL,
	"deleted_at" timestamp with time zone,
	CONSTRAINT "events_rev_unique" UNIQUE("rev")
);
--> statement-breakpoint
CREATE TABLE "import_runs" (
	"id" integer PRIMARY KEY GENERATED ALWAYS AS IDENTITY (sequence name "import_runs_id_seq" INCREMENT BY 1 MINVALUE 1 MAXVALUE 2147483647 START WITH 1 CACHE 1),
	"source" text NOT NULL,
	"trigger" text NOT NULL,
	"started_at" timestamp with time zone DEFAULT now() NOT NULL,
	"finished_at" timestamp with time zone,
	"status" text,
	"body_sha256" text,
	"row_count" integer,
	"changed_count" integer,
	"removed_count" integer,
	"corrections_resolved" integer,
	"error" text
);
--> statement-breakpoint
CREATE TABLE "info_pages" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"title" text NOT NULL,
	"doc" jsonb NOT NULL,
	"sort_order" integer DEFAULT 0 NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	"rev" bigint DEFAULT 0 NOT NULL,
	"deleted_at" timestamp with time zone,
	CONSTRAINT "info_pages_rev_unique" UNIQUE("rev")
);
--> statement-breakpoint
CREATE TABLE "map_preferences" (
	"eol_code" text PRIMARY KEY NOT NULL,
	"course_name" text NOT NULL,
	"waterproof_map" boolean DEFAULT false NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	"rev" bigint DEFAULT 0 NOT NULL,
	"deleted_at" timestamp with time zone,
	CONSTRAINT "map_preferences_rev_unique" UNIQUE("rev")
);
--> statement-breakpoint
CREATE TABLE "payment_group_members" (
	"payment_group_id" uuid NOT NULL,
	"eol_code" text NOT NULL,
	"price_override_cents" integer,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	"rev" bigint DEFAULT 0 NOT NULL,
	"deleted_at" timestamp with time zone,
	CONSTRAINT "payment_group_members_payment_group_id_eol_code_pk" PRIMARY KEY("payment_group_id","eol_code"),
	CONSTRAINT "payment_group_members_rev_unique" UNIQUE("rev")
);
--> statement-breakpoint
CREATE TABLE "payment_groups" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"name" text NOT NULL,
	"color_hex" text,
	"price_override_cents" integer,
	"auto_from_registrations" boolean DEFAULT false NOT NULL,
	"uses_vouchers" boolean DEFAULT false NOT NULL,
	"sort_order" integer DEFAULT 0 NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	"rev" bigint DEFAULT 0 NOT NULL,
	"deleted_at" timestamp with time zone,
	CONSTRAINT "payment_groups_rev_unique" UNIQUE("rev"),
	CONSTRAINT "payment_groups_color_check" CHECK ("payment_groups"."color_hex" ~ '^#[0-9A-Fa-f]{6}$')
);
--> statement-breakpoint
CREATE TABLE "registrations" (
	"event_id" uuid NOT NULL,
	"eol_code" text NOT NULL,
	"course_id" uuid,
	"competition_group_id" uuid NOT NULL,
	"price_cents" integer NOT NULL,
	"paid_cents" integer NOT NULL,
	"payment_method" text NOT NULL,
	"payment_group_id" uuid,
	"voucher_id" uuid,
	"device_id" uuid NOT NULL,
	"registered_at" timestamp with time zone NOT NULL,
	"changed_at" timestamp with time zone NOT NULL,
	"cancelled_at" timestamp with time zone,
	"last_device_event_position" bigint NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	"rev" bigint DEFAULT 0 NOT NULL,
	CONSTRAINT "registrations_event_id_eol_code_pk" PRIMARY KEY("event_id","eol_code"),
	CONSTRAINT "registrations_rev_unique" UNIQUE("rev"),
	CONSTRAINT "registrations_payment_method_check" CHECK ("registrations"."payment_method" in ('cash', 'debt', 'transfer', 'other', 'stebby'))
);
--> statement-breakpoint
CREATE TABLE "reserved_codes" (
	"code" text PRIMARY KEY NOT NULL,
	"claimed_at" timestamp with time zone,
	"claimed_by_device" uuid,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	"rev" bigint DEFAULT 0 NOT NULL,
	"deleted_at" timestamp with time zone,
	CONSTRAINT "reserved_codes_rev_unique" UNIQUE("rev")
);
--> statement-breakpoint
CREATE TABLE "sync_meta" (
	"id" boolean PRIMARY KEY DEFAULT true NOT NULL,
	"epoch" uuid DEFAULT gen_random_uuid() NOT NULL,
	CONSTRAINT "sync_meta_single_row" CHECK ("sync_meta"."id")
);
--> statement-breakpoint
CREATE TABLE "vouchers" (
	"id" uuid PRIMARY KEY DEFAULT gen_random_uuid() NOT NULL,
	"payment_group_id" uuid NOT NULL,
	"eol_code" text NOT NULL,
	"note" text,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"created_by" uuid,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	"rev" bigint DEFAULT 0 NOT NULL,
	"deleted_at" timestamp with time zone,
	CONSTRAINT "vouchers_rev_unique" UNIQUE("rev")
);
--> statement-breakpoint
ALTER TABLE "competitor_corrections" ADD CONSTRAINT "competitor_corrections_device_id_devices_id_fk" FOREIGN KEY ("device_id") REFERENCES "public"."devices"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "courses" ADD CONSTRAINT "courses_event_id_events_id_fk" FOREIGN KEY ("event_id") REFERENCES "public"."events"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "device_events" ADD CONSTRAINT "device_events_stream_id_device_streams_stream_id_fk" FOREIGN KEY ("stream_id") REFERENCES "public"."device_streams"("stream_id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "device_events" ADD CONSTRAINT "device_events_device_id_devices_id_fk" FOREIGN KEY ("device_id") REFERENCES "public"."devices"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "device_streams" ADD CONSTRAINT "device_streams_device_id_devices_id_fk" FOREIGN KEY ("device_id") REFERENCES "public"."devices"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "devices" ADD CONSTRAINT "devices_created_by_admin_users_id_fk" FOREIGN KEY ("created_by") REFERENCES "public"."admin_users"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "payment_group_members" ADD CONSTRAINT "payment_group_members_payment_group_id_payment_groups_id_fk" FOREIGN KEY ("payment_group_id") REFERENCES "public"."payment_groups"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "registrations" ADD CONSTRAINT "registrations_device_id_devices_id_fk" FOREIGN KEY ("device_id") REFERENCES "public"."devices"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "reserved_codes" ADD CONSTRAINT "reserved_codes_claimed_by_device_devices_id_fk" FOREIGN KEY ("claimed_by_device") REFERENCES "public"."devices"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "vouchers" ADD CONSTRAINT "vouchers_payment_group_id_payment_groups_id_fk" FOREIGN KEY ("payment_group_id") REFERENCES "public"."payment_groups"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "vouchers" ADD CONSTRAINT "vouchers_created_by_admin_users_id_fk" FOREIGN KEY ("created_by") REFERENCES "public"."admin_users"("id") ON DELETE no action ON UPDATE no action;--> statement-breakpoint
CREATE UNIQUE INDEX "competition_groups_name_live_idx" ON "competition_groups" USING btree ("name") WHERE "competition_groups"."deleted_at" is null;--> statement-breakpoint
CREATE INDEX "competitor_corrections_open_idx" ON "competitor_corrections" USING btree ("eol_code") WHERE "competitor_corrections"."status" = 'open';--> statement-breakpoint
CREATE INDEX "competitors_name_idx" ON "competitors" USING btree ("last_name","first_name");--> statement-breakpoint
CREATE INDEX "courses_event_idx" ON "courses" USING btree ("event_id");--> statement-breakpoint
CREATE INDEX "device_events_id_idx" ON "device_events" USING btree ("id");--> statement-breakpoint
CREATE INDEX "events_date_idx" ON "events" USING btree ("event_date");--> statement-breakpoint
CREATE INDEX "import_runs_source_started_idx" ON "import_runs" USING btree ("source","started_at" DESC NULLS LAST);--> statement-breakpoint
CREATE INDEX "payment_group_members_code_idx" ON "payment_group_members" USING btree ("eol_code");--> statement-breakpoint
CREATE INDEX "registrations_code_idx" ON "registrations" USING btree ("eol_code");--> statement-breakpoint
CREATE INDEX "registrations_payment_group_idx" ON "registrations" USING btree ("payment_group_id","eol_code") WHERE "registrations"."payment_group_id" is not null and "registrations"."cancelled_at" is null;--> statement-breakpoint
CREATE INDEX "registrations_voucher_idx" ON "registrations" USING btree ("voucher_id") WHERE "registrations"."voucher_id" is not null and "registrations"."cancelled_at" is null;--> statement-breakpoint
CREATE INDEX "vouchers_group_code_idx" ON "vouchers" USING btree ("payment_group_id","eol_code");