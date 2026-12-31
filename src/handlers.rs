// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Chain8:Reserve
// SPDX-License-Identifier: Apache-2.0

//! Chain8:Reserve HTTP handlers - pinned close intake, valuation recording,
//! par-check verdicts and attestation reads.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use uuid::Uuid;

use crate::auth;
use crate::config::ReserveConfig;
use crate::policy::Engine;

/// Shared application state bound into the shell.
#[derive(Clone)]
pub struct AppState {
    /// Reserve configuration.
    pub config: Arc<ReserveConfig>,
    /// Capped PostgreSQL pool.
    pub pool: sqlx::PgPool,
    /// Shield policy engine - step 5 is the only gate.
    pub policy: Arc<Engine>,
    /// Certificate workload map for bearer-first fallback authentication.
    pub workload_registry: sentin8::auth::workload_registry::WorkloadMap,
}

/// Liveness payload returned by `GET /v1/health`.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct HealthBuild {
    /// `ok` while the process is live.
    pub status: String,
    /// Service short name.
    pub service: String,
    /// Build identity.
    pub version: String,
    /// Build hash.
    pub build: String,
}

/// Verdict for one asset-day close.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct VerdictView {
    /// Asset identifier.
    pub asset_id: i64,
    /// Calendar ordinal.
    pub day: i32,
    /// Latest accepted version, or zero before any valuation.
    pub version: i64,
    /// `incomplete`, `breached` or `covered`.
    pub verdict: String,
    /// Shortfall when breached.
    pub shortfall: Option<i64>,
    /// Headroom when covered.
    pub headroom: Option<i64>,
}

/// Query parameters for a close verdict.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct CloseQuery {
    /// Asset identifier.
    pub asset_id: i64,
    /// Calendar ordinal.
    pub day: i32,
}

/// Position in a valuation write.
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct PositionInput {
    /// Position identifier.
    pub position_id: i64,
    /// Eligible reserve class.
    pub asset_class: i64,
    /// Value in reference-currency minor units.
    pub value: i64,
    /// Whether the position is encumbered.
    pub encumbered: bool,
}

/// Valuation write body.
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ValuationRequest {
    /// Asset identifier.
    pub asset_id: i64,
    /// Calendar ordinal.
    pub day: i32,
    /// Increasing evidence version.
    pub version: i64,
    /// Evidence identity.
    pub evidence: i64,
    /// Positions at the pinned cutoff.
    pub positions: Vec<PositionInput>,
}

/// Set transaction-local tenant context on the connection.
async fn set_tenant_context(
    conn: &mut sqlx::PgConnection,
    env_id: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT sentin8_set_tenant_context($1)")
        .bind(env_id)
        .execute(conn)
        .await
        .map(|_| ())
}

/// Map a database failure to a sanitized HTTP 500.
fn err_db<E>(_: E) -> (StatusCode, String) {
    (StatusCode::INTERNAL_SERVER_ERROR, "database error".into())
}

/// Authorize one reserve action after identity verification.
async fn authorize(
    state: &AppState,
    headers: &HeaderMap,
    action: &str,
) -> Result<auth::AuthContext, (StatusCode, String)> {
    let a = auth::verify(&state.workload_registry, &state.config, headers).await?;
    crate::policy::require(
        &state.policy,
        &a,
        headers,
        sentin8::shield::EvalTarget::new(action),
    )
    .await?;
    Ok(a)
}

/// Liveness probe for Captain.
#[utoipa::path(
    get,
    path = "/v1/health",
    responses((status = 200, description = "Liveness", body = HealthBuild)),
    tag = "meta"
)]
pub async fn health() -> Json<HealthBuild> {
    Json(HealthBuild {
        status: "ok".into(),
        service: "reserve".into(),
        version: sentin8::build_info::id(),
        build: sentin8::build_info::build_hash().to_string(),
    })
}

/// Read the latest par-check verdict for an asset-day close.
#[utoipa::path(
    get,
    path = "/v1/par-checks",
    params(CloseQuery),
    responses(
        (status = 200, description = "Verdict", body = VerdictView),
        (status = 404, description = "Close not found"),
        (status = 403, description = "Missing chain8:reserve:checks:read")
    ),
    security(("chain8:reserve:checks:read" = [])),
    tag = "reserve"
)]
pub async fn par_check(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<CloseQuery>,
) -> Result<Json<VerdictView>, (StatusCode, String)> {
    let a = authorize(&state, &headers, "chain8:reserve:checks:read").await?;
    let mut conn = state.pool.begin().await.map_err(err_db)?;
    set_tenant_context(&mut conn, a.env_id())
        .await
        .map_err(err_db)?;
    let close = sqlx::query(
        "SELECT asset_id, day FROM reserve.closes WHERE env_id = $1 AND asset_id = $2 AND day = $3",
    )
    .bind(a.env_id())
    .bind(query.asset_id)
    .bind(query.day)
    .fetch_optional(&mut *conn)
    .await
    .map_err(err_db)?
    .ok_or_else(|| (StatusCode::NOT_FOUND, "close not found".into()))?;
    let latest = sqlx::query(
        "SELECT version, verdict, shortfall, headroom FROM reserve.valuations \
         WHERE env_id = $1 AND asset_id = $2 AND day = $3 ORDER BY version DESC LIMIT 1",
    )
    .bind(a.env_id())
    .bind(query.asset_id)
    .bind(query.day)
    .fetch_optional(&mut *conn)
    .await
    .map_err(err_db)?;
    conn.commit().await.map_err(err_db)?;
    let asset_id: i64 = close.get("asset_id");
    let day: i32 = close.get("day");
    match latest {
        Some(row) => Ok(Json(VerdictView {
            asset_id,
            day,
            version: row.get("version"),
            verdict: row.get("verdict"),
            shortfall: row.get("shortfall"),
            headroom: row.get("headroom"),
        })),
        None => Ok(Json(VerdictView {
            asset_id,
            day,
            version: 0,
            verdict: "incomplete".into(),
            shortfall: None,
            headroom: None,
        })),
    }
}

/// Record a verified valuation against the original close pin.
#[utoipa::path(
    post,
    path = "/v1/valuations",
    request_body = ValuationRequest,
    responses(
        (status = 200, description = "Verdict after recording", body = VerdictView),
        (status = 409, description = "Stale or conflicting evidence"),
        (status = 403, description = "Missing chain8:reserve:checks:write")
    ),
    security(("chain8:reserve:checks:write" = [])),
    tag = "reserve"
)]
pub async fn record_valuation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ValuationRequest>,
) -> Result<Json<VerdictView>, (StatusCode, String)> {
    let a = authorize(&state, &headers, "chain8:reserve:checks:write").await?;
    let mut conn = state.pool.begin().await.map_err(err_db)?;
    set_tenant_context(&mut conn, a.env_id())
        .await
        .map_err(err_db)?;
    let close = sqlx::query(
        "SELECT supply, par, backing_basis, reserved, eligible_classes FROM reserve.closes \
         WHERE env_id = $1 AND asset_id = $2 AND day = $3 FOR UPDATE",
    )
    .bind(a.env_id())
    .bind(body.asset_id)
    .bind(body.day)
    .fetch_optional(&mut *conn)
    .await
    .map_err(err_db)?
    .ok_or_else(|| (StatusCode::NOT_FOUND, "close not found".into()))?;
    let supply: i64 = close.get("supply");
    let par: i64 = close.get("par");
    let basis: String = close.get("backing_basis");
    if !matches!(basis.as_str(), "par" | "nav" | "quantity") {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "close carries an unknown backing basis".into(),
        ));
    }
    let reserved: i64 = close.get("reserved");
    let classes: Vec<i64> = close.get("eligible_classes");
    // A position must name one of the asset's registered classes. An unknown
    // class is refused rather than silently valued at zero, and an eligible
    // position classifies coverage only while the asset marks it eligible.
    let known: Vec<i64> = sqlx::query_scalar(
        "SELECT class_id FROM reserve.classes WHERE env_id = $1 AND asset_id = $2",
    )
    .bind(a.env_id())
    .bind(body.asset_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(err_db)?;
    for position in &body.positions {
        if !known.contains(&position.asset_class) {
            return Err((
                StatusCode::UNPROCESSABLE_ENTITY,
                format!(
                    "position {} names an unknown reserve class {}",
                    position.position_id, position.asset_class
                ),
            ));
        }
    }
    let eligible: i64 = body
        .positions
        .iter()
        .filter(|position| !position.encumbered && classes.contains(&position.asset_class))
        .map(|position| position.value)
        .sum();
    // The required reserve is supply times the pinned per-unit value on the
    // asset's declared backing basis (`design/asset-types.md` section 3.1).
    let required = supply
        .checked_mul(par)
        .ok_or_else(|| (StatusCode::UNPROCESSABLE_ENTITY, "overflow".into()))?;
    let (verdict, shortfall, headroom) = if eligible < required {
        ("breached", Some(required - eligible), None)
    } else {
        (
            "covered",
            None,
            Some((eligible - required).saturating_sub(reserved)),
        )
    };
    let inserted = sqlx::query(
        "INSERT INTO reserve.valuations \
         (env_id, asset_id, day, version, evidence, eligible_value, verdict, shortfall, headroom) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
         ON CONFLICT (env_id, asset_id, day, version) DO NOTHING",
    )
    .bind(a.env_id())
    .bind(body.asset_id)
    .bind(body.day)
    .bind(body.version)
    .bind(body.evidence)
    .bind(eligible)
    .bind(verdict)
    .bind(shortfall)
    .bind(headroom)
    .execute(&mut *conn)
    .await
    .map_err(err_db)?;
    if inserted.rows_affected() == 0 {
        return Err((
            StatusCode::CONFLICT,
            "valuation version already recorded".into(),
        ));
    }
    conn.commit().await.map_err(err_db)?;
    Ok(Json(VerdictView {
        asset_id: body.asset_id,
        day: body.day,
        version: body.version,
        verdict: verdict.to_string(),
        shortfall,
        headroom,
    }))
}

/// Read the latest attestation summary for an asset.
#[utoipa::path(
    get,
    path = "/v1/attestations/latest",
    responses(
        (status = 200, description = "Attestation reference"),
        (status = 403, description = "Missing chain8:reserve:attestations:read")
    ),
    security(("chain8:reserve:attestations:read" = [])),
    tag = "reserve"
)]
pub async fn latest_attestation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<CloseQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let a = authorize(&state, &headers, "chain8:reserve:attestations:read").await?;
    let mut conn = state.pool.begin().await.map_err(err_db)?;
    set_tenant_context(&mut conn, a.env_id())
        .await
        .map_err(err_db)?;
    let row = sqlx::query(
        "SELECT evidence, credential_ref, encode(digest, 'hex') AS digest, fetched_at \
         FROM reserve.attestations WHERE env_id = $1 AND asset_id = $2 AND day = $3 \
         ORDER BY evidence DESC LIMIT 1",
    )
    .bind(a.env_id())
    .bind(query.asset_id)
    .bind(query.day)
    .fetch_optional(&mut *conn)
    .await
    .map_err(err_db)?
    .ok_or_else(|| (StatusCode::NOT_FOUND, "attestation not found".into()))?;
    conn.commit().await.map_err(err_db)?;
    Ok(Json(serde_json::json!({
        "evidence": row.get::<i64, _>("evidence"),
        "credential_ref": row.get::<String, _>("credential_ref"),
        "digest": row.get::<String, _>("digest"),
    })))
}

/// Pinned close input from the finalized node day-close.
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct PinCloseRequest {
    /// Asset identifier.
    pub asset_id: i64,
    /// Calendar ordinal.
    pub day: i32,
    /// Cutoff instant.
    pub cutoff: i64,
    /// Reference currency code, uppercase letters.
    pub currency: String,
    /// Custody account identifier.
    pub account_id: i64,
    /// Finalized block height.
    pub height: i64,
    /// Hex-encoded state root.
    pub state_root: String,
    /// Supply at the close.
    pub supply: i64,
    /// Per-unit value on the asset's backing basis.
    pub par: i64,
    /// Backing basis: `par`, `nav` or `quantity`. Defaults to `par`.
    #[serde(default = "default_basis")]
    pub basis: String,
    /// Reserved claims.
    pub reserved: i64,
}

fn default_basis() -> String {
    "par".into()
}

/// Pin the immutable close from a finalized node day-close.
#[utoipa::path(
    post,
    path = "/v1/closes",
    request_body = PinCloseRequest,
    responses(
        (status = 200, description = "Close pinned"),
        (status = 400, description = "Invalid close"),
        (status = 409, description = "Close already pinned with different facts"),
        (status = 403, description = "Missing chain8:reserve:checks:write")
    ),
    security(("chain8:reserve:checks:write" = [])),
    tag = "reserve"
)]
pub async fn pin_close(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<PinCloseRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let a = authorize(&state, &headers, "chain8:reserve:checks:write").await?;
    let root = unhex_bytes(&body.state_root)?;
    if root.len() != 32 {
        return Err((
            StatusCode::BAD_REQUEST,
            "state_root must be 32 bytes".into(),
        ));
    }
    let mut conn = state.pool.begin().await.map_err(err_db)?;
    set_tenant_context(&mut conn, a.env_id())
        .await
        .map_err(err_db)?;
    // The eligible set is the asset's registered eligible classes at pin time.
    // Taking it from the caller let a close claim eligibility the asset does
    // not have; the class table is the single source of truth.
    let eligible_classes: Vec<i64> = sqlx::query_scalar(
        "SELECT class_id FROM reserve.classes \
         WHERE env_id = $1 AND asset_id = $2 AND eligible \
         ORDER BY class_id",
    )
    .bind(a.env_id())
    .bind(body.asset_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(err_db)?;
    if eligible_classes.is_empty() {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "the asset has no eligible reserve classes: register them before pinning a close"
                .into(),
        ));
    }
    let basis = body.basis.trim();
    if !matches!(basis, "par" | "nav" | "quantity") {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "basis must be par, nav or quantity".into(),
        ));
    }
    if body.currency.len() < 3 || !body.currency.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "currency must be at least three uppercase letters".into(),
        ));
    }
    let inserted = sqlx::query(
        "INSERT INTO reserve.closes \
         (env_id, asset_id, day, cutoff, currency, account_id, height, state_root, supply, par, backing_basis, reserved, eligible_classes) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13) \
         ON CONFLICT (env_id, asset_id, day) DO NOTHING",
    )
    .bind(a.env_id())
    .bind(body.asset_id)
    .bind(body.day)
    .bind(body.cutoff)
    .bind(&body.currency)
    .bind(body.account_id)
    .bind(body.height)
    .bind(&root)
    .bind(body.supply)
    .bind(body.par)
    .bind(basis)
    .bind(body.reserved)
    .bind(&eligible_classes)
    .execute(&mut *conn)
    .await
    .map_err(err_db)?;
    if inserted.rows_affected() == 0 {
        let existing = sqlx::query(
            "SELECT height, supply, par, basis, reserved FROM reserve.closes \
             WHERE env_id = $1 AND asset_id = $2 AND day = $3",
        )
        .bind(a.env_id())
        .bind(body.asset_id)
        .bind(body.day)
        .fetch_one(&mut *conn)
        .await
        .map_err(err_db)?;
        let same = existing.get::<i64, _>("height") == body.height
            && existing.get::<i64, _>("supply") == body.supply
            && existing.get::<i64, _>("par") == body.par
            && existing.get::<String, _>("backing_basis") == basis
            && existing.get::<i64, _>("reserved") == body.reserved;
        conn.commit().await.map_err(err_db)?;
        if !same {
            return Err((
                StatusCode::CONFLICT,
                "close already pinned with different facts".into(),
            ));
        }
        return Ok(Json(
            serde_json::json!({ "asset_id": body.asset_id, "day": body.day, "pinned": true, "replayed": true }),
        ));
    }
    conn.commit().await.map_err(err_db)?;
    Ok(Json(
        serde_json::json!({ "asset_id": body.asset_id, "day": body.day, "pinned": true, "replayed": false }),
    ))
}

/// Decode a hex string into bytes.
fn unhex_bytes(input: &str) -> Result<Vec<u8>, (StatusCode, String)> {
    if input.len() % 2 != 0 {
        return Err((StatusCode::BAD_REQUEST, "odd hex length".into()));
    }
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks(2) {
        let high = (pair[0] as char)
            .to_digit(16)
            .ok_or_else(|| (StatusCode::BAD_REQUEST, "invalid hex".to_string()))?;
        let low = (pair[1] as char)
            .to_digit(16)
            .ok_or_else(|| (StatusCode::BAD_REQUEST, "invalid hex".to_string()))?;
        out.push(((high << 4) | low) as u8);
    }
    Ok(out)
}

/// Attestation record metadata.
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AttestationRequest {
    /// Asset identifier.
    pub asset_id: i64,
    /// Calendar ordinal.
    pub day: i32,
    /// Evidence identity.
    pub evidence: i64,
    /// Hex-encoded SHA-256 evidence digest.
    pub digest: String,
    /// Secret reference for the custodian credential; never the credential value.
    pub credential_ref: String,
}

/// Record a custodian attestation reference without storing the credential.
#[utoipa::path(
    post,
    path = "/v1/attestations",
    request_body = AttestationRequest,
    responses(
        (status = 200, description = "Attestation recorded"),
        (status = 400, description = "Invalid digest"),
        (status = 403, description = "Missing chain8:reserve:checks:write")
    ),
    security(("chain8:reserve:checks:write" = [])),
    tag = "reserve"
)]
pub async fn record_attestation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<AttestationRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let a = authorize(&state, &headers, "chain8:reserve:checks:write").await?;
    let digest = unhex_bytes(&body.digest)?;
    if digest.len() != 32 {
        return Err((StatusCode::BAD_REQUEST, "digest must be 32 bytes".into()));
    }
    if body.credential_ref.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "credential_ref required".into()));
    }
    let attestation_id = Uuid::new_v4();
    let mut conn = state.pool.begin().await.map_err(err_db)?;
    set_tenant_context(&mut conn, a.env_id())
        .await
        .map_err(err_db)?;
    let inserted = sqlx::query(
        "INSERT INTO reserve.attestations \
         (env_id, attestation_id, asset_id, day, evidence, digest, credential_ref) \
         VALUES ($1, $2, $3, $4, $5, $6, $7) \
         ON CONFLICT (env_id, attestation_id) DO NOTHING",
    )
    .bind(a.env_id())
    .bind(attestation_id)
    .bind(body.asset_id)
    .bind(body.day)
    .bind(body.evidence)
    .bind(&digest)
    .bind(&body.credential_ref)
    .execute(&mut *conn)
    .await
    .map_err(err_db)?;
    conn.commit().await.map_err(err_db)?;
    Ok(Json(serde_json::json!({
        "attestation_id": attestation_id,
        "recorded": inserted.rows_affected() == 1,
    })))
}

/// Internal schedule trigger for the daily per-asset par check.
#[utoipa::path(
    post,
    path = "/v1/internal/schedules/run",
    request_body = serde_json::Value,
    responses(
        (status = 200, description = "Schedule handled"),
        (status = 403, description = "Missing chain8:reserve:schedules:write")
    ),
    security(("chain8:reserve:schedules:write" = [])),
    tag = "reserve"
)]
pub async fn run_schedule(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let a = authorize(&state, &headers, "chain8:reserve:schedules:write").await?;
    let schedule_type = body["schedule_type"]
        .as_str()
        .unwrap_or("par-check")
        .to_string();
    let mut conn = state.pool.begin().await.map_err(err_db)?;
    set_tenant_context(&mut conn, a.env_id())
        .await
        .map_err(err_db)?;
    let incomplete: i64 = sqlx::query_scalar(
        "SELECT count(*)::int8 FROM reserve.closes c \
         WHERE c.env_id = $1 AND NOT EXISTS ( \
             SELECT 1 FROM reserve.valuations v \
             WHERE v.env_id = c.env_id AND v.asset_id = c.asset_id AND v.day = c.day)",
    )
    .bind(a.env_id())
    .fetch_one(&mut *conn)
    .await
    .map_err(err_db)?;
    conn.commit().await.map_err(err_db)?;
    Ok(Json(serde_json::json!({
        "schedule_type": schedule_type,
        "incomplete_closes": incomplete,
    })))
}
