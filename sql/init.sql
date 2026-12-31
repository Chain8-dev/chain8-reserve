-- SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
-- SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
-- SPDX-FileCopyrightText: Copyright Contributors to the Chain8:Reserve
-- SPDX-License-Identifier: Apache-2.0

-- Chain8:Reserve - schema `reserve`: pinned closes, custodian positions,
-- valuation revisions and par-check results.

CREATE SCHEMA IF NOT EXISTS reserve;

CREATE TABLE IF NOT EXISTS reserve.asset_types (
    env_id              UUID NOT NULL,
    asset_id            BIGINT NOT NULL,
    asset_type          TEXT NOT NULL,
    backing_basis       TEXT NOT NULL CHECK (backing_basis IN ('par', 'nav', 'quantity')),
    redemption_basis    TEXT NOT NULL CHECK (redemption_basis IN ('par', 'nav', 'in_kind', 'none')),
    mint_evidence       TEXT NOT NULL CHECK (mint_evidence IN ('fiat_posting', 'subscription', 'custody_attestation', 'in_kind_deposit')),
    income_allowed      BOOLEAN NOT NULL DEFAULT false,
    decimals            INTEGER NOT NULL CHECK (decimals BETWEEN 0 AND 18),
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (env_id, asset_id)
);

CREATE TABLE IF NOT EXISTS reserve.closes (
    env_id          UUID NOT NULL,
    asset_id        BIGINT NOT NULL,
    day             INTEGER NOT NULL CHECK (day > 0),
    cutoff          BIGINT NOT NULL CHECK (cutoff > 0),
    currency        TEXT NOT NULL CHECK (char_length(currency) >= 3 AND currency = upper(currency)),
    account_id      BIGINT NOT NULL,
    height          BIGINT NOT NULL CHECK (height > 0),
    state_root      BYTEA NOT NULL CHECK (octet_length(state_root) = 32),
    supply          BIGINT NOT NULL CHECK (supply >= 0),
    par             BIGINT NOT NULL CHECK (par > 0),
    backing_basis   TEXT NOT NULL DEFAULT 'par'
                    CHECK (backing_basis IN ('par', 'nav', 'quantity')),
    reserved        BIGINT NOT NULL CHECK (reserved >= 0),
    eligible_classes BIGINT[] NOT NULL,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (env_id, asset_id, day)
);

-- The asset's eligible reserve classes, as NAMED rows. One row per
-- (asset, class): a code, the human label and whether the class counts toward
-- the asset's par coverage. The pinned close's eligible set is derived from
-- these rows, never sent by a caller and never a bare number in a form.
CREATE TABLE IF NOT EXISTS reserve.classes (
    env_id          UUID NOT NULL,
    asset_id        BIGINT NOT NULL,
    class_id        BIGINT NOT NULL CHECK (class_id > 0),
    code            TEXT NOT NULL,
    label           TEXT NOT NULL,
    eligible        BOOLEAN NOT NULL DEFAULT true,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (env_id, asset_id, class_id),
    UNIQUE (env_id, asset_id, code)
);
CREATE INDEX IF NOT EXISTS idx_reserve_classes_asset
    ON reserve.classes (env_id, asset_id);

CREATE TABLE IF NOT EXISTS reserve.positions (
    env_id          UUID NOT NULL,
    asset_id        BIGINT NOT NULL,
    day             INTEGER NOT NULL,
    evidence        BIGINT NOT NULL,
    position_id     BIGINT NOT NULL,
    asset_class     BIGINT NOT NULL,
    value           BIGINT NOT NULL CHECK (value >= 0),
    encumbered      BOOLEAN NOT NULL DEFAULT false,
    PRIMARY KEY (env_id, asset_id, day, evidence, position_id)
);

CREATE TABLE IF NOT EXISTS reserve.valuations (
    env_id          UUID NOT NULL,
    asset_id        BIGINT NOT NULL,
    day             INTEGER NOT NULL,
    version         BIGINT NOT NULL CHECK (version > 0),
    evidence        BIGINT NOT NULL CHECK (evidence > 0),
    eligible_value  BIGINT NOT NULL CHECK (eligible_value >= 0),
    verdict         TEXT NOT NULL CHECK (verdict IN ('incomplete', 'breached', 'covered')),
    shortfall       BIGINT, 
    headroom        BIGINT,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (env_id, asset_id, day, version),
    UNIQUE (env_id, asset_id, day, evidence)
);

CREATE TABLE IF NOT EXISTS reserve.par_checks (
    env_id          UUID NOT NULL,
    asset_id        BIGINT NOT NULL,
    day             INTEGER NOT NULL,
    version         BIGINT NOT NULL,
    outcome         TEXT NOT NULL,
    checked_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (env_id, asset_id, day, version)
);

CREATE TABLE IF NOT EXISTS reserve.attestations (
    env_id          UUID NOT NULL,
    attestation_id  UUID NOT NULL,
    asset_id        BIGINT NOT NULL,
    day             INTEGER NOT NULL,
    evidence        BIGINT NOT NULL,
    digest          BYTEA NOT NULL CHECK (octet_length(digest) = 32),
    credential_ref  TEXT NOT NULL,
    fetched_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (env_id, attestation_id)
);

ALTER TABLE reserve.asset_types ENABLE ROW LEVEL SECURITY;
ALTER TABLE reserve.asset_types FORCE ROW LEVEL SECURITY;
CREATE POLICY reserve_asset_types_tenant ON reserve.asset_types
    USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id())
    WITH CHECK (sentin8_context_initialized() AND env_id = sentin8_current_env_id());

ALTER TABLE reserve.classes ENABLE ROW LEVEL SECURITY;
ALTER TABLE reserve.classes FORCE ROW LEVEL SECURITY;
CREATE POLICY reserve_classes_tenant ON reserve.classes
    USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id())
    WITH CHECK (sentin8_context_initialized() AND env_id = sentin8_current_env_id());

ALTER TABLE reserve.closes ENABLE ROW LEVEL SECURITY;
ALTER TABLE reserve.closes FORCE ROW LEVEL SECURITY;
CREATE POLICY reserve_closes_tenant ON reserve.closes
    USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id())
    WITH CHECK (sentin8_context_initialized() AND env_id = sentin8_current_env_id());

ALTER TABLE reserve.positions ENABLE ROW LEVEL SECURITY;
ALTER TABLE reserve.positions FORCE ROW LEVEL SECURITY;
CREATE POLICY reserve_positions_tenant ON reserve.positions
    USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id())
    WITH CHECK (sentin8_context_initialized() AND env_id = sentin8_current_env_id());

ALTER TABLE reserve.valuations ENABLE ROW LEVEL SECURITY;
ALTER TABLE reserve.valuations FORCE ROW LEVEL SECURITY;
CREATE POLICY reserve_valuations_tenant ON reserve.valuations
    USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id())
    WITH CHECK (sentin8_context_initialized() AND env_id = sentin8_current_env_id());

ALTER TABLE reserve.par_checks ENABLE ROW LEVEL SECURITY;
ALTER TABLE reserve.par_checks FORCE ROW LEVEL SECURITY;
CREATE POLICY reserve_par_checks_tenant ON reserve.par_checks
    USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id())
    WITH CHECK (sentin8_context_initialized() AND env_id = sentin8_current_env_id());

ALTER TABLE reserve.attestations ENABLE ROW LEVEL SECURITY;
ALTER TABLE reserve.attestations FORCE ROW LEVEL SECURITY;
CREATE POLICY reserve_attestations_tenant ON reserve.attestations
    USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id())
    WITH CHECK (sentin8_context_initialized() AND env_id = sentin8_current_env_id());

CREATE TABLE IF NOT EXISTS reserve.outbox (
    id                  UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    env_id              UUID NOT NULL,
    event_type          TEXT NOT NULL,
    stream_family       TEXT NOT NULL,
    payload             JSONB NOT NULL,
    publisher_id_token  TEXT,
    publisher_subject   TEXT,
    relayed             BOOLEAN NOT NULL DEFAULT false,
    relayed_at          TIMESTAMPTZ,
    relay_attempts      INTEGER NOT NULL DEFAULT 0,
    next_retry_at       TIMESTAMPTZ,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS idx_reserve_outbox_unrelayed
    ON reserve.outbox (created_at) WHERE relayed = false;
ALTER TABLE reserve.outbox ENABLE ROW LEVEL SECURITY;
ALTER TABLE reserve.outbox FORCE ROW LEVEL SECURITY;
CREATE POLICY reserve_outbox_select ON reserve.outbox FOR SELECT
    USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id());
CREATE POLICY reserve_outbox_insert ON reserve.outbox FOR INSERT
    WITH CHECK (sentin8_context_initialized() AND env_id = sentin8_current_env_id());
CREATE POLICY reserve_outbox_update ON reserve.outbox FOR UPDATE
    USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id());

CREATE OR REPLACE FUNCTION reserve.reserve_notify_outbox() RETURNS TRIGGER
LANGUAGE plpgsql AS $fn$
BEGIN
    PERFORM pg_notify('reserve_outbox_changed', '');
    RETURN NEW;
END;
$fn$;
DROP TRIGGER IF EXISTS reserve_outbox_notify ON reserve.outbox;
CREATE TRIGGER reserve_outbox_notify AFTER INSERT ON reserve.outbox
    FOR EACH ROW EXECUTE FUNCTION reserve.reserve_notify_outbox();

CREATE TABLE IF NOT EXISTS reserve.audit_journal (
    id              UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    env_id          UUID NOT NULL,
    action          TEXT NOT NULL,
    target_resource_type TEXT,
    target_resource_id    TEXT,
    actor_user_id   TEXT,
    actor_subject_type TEXT,
    severity        TEXT NOT NULL DEFAULT 'info',
    correlation_id  TEXT,
    before_state    JSONB,
    after_state     JSONB,
    details         JSONB,
    pushed          BOOLEAN NOT NULL DEFAULT false,
    pushed_at       TIMESTAMPTZ,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS idx_reserve_audit_journal_unpushed
    ON reserve.audit_journal (created_at) WHERE pushed = false;
ALTER TABLE reserve.audit_journal ENABLE ROW LEVEL SECURITY;
ALTER TABLE reserve.audit_journal FORCE ROW LEVEL SECURITY;
CREATE POLICY reserve_audit_journal_dml ON reserve.audit_journal
    USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id())
    WITH CHECK (sentin8_context_initialized() AND env_id = sentin8_current_env_id());

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'chain8_reserve_service') THEN
        ALTER ROLE chain8_reserve_service SET search_path = reserve, public;
        GRANT USAGE ON SCHEMA reserve TO chain8_reserve_service;
        GRANT SELECT, INSERT, UPDATE ON ALL TABLES IN SCHEMA reserve TO chain8_reserve_service;
        GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA reserve TO chain8_reserve_service;
    END IF;
END $$;
