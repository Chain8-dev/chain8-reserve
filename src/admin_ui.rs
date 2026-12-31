// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Chain8:Reserve
// SPDX-License-Identifier: Apache-2.0

//! Chain8:Reserve operator surface - SDUI page and data definitions
//! (`DESIGN.md` §4).
//!
//! The console is a rendering host: this service describes its admin pages
//! here and `admin_ui` in the service registration publishes the sidebar
//! entries. The daily par test is per asset at the day-close block height;
//! no asset's surplus offsets another's shortfall, and the operator surface
//! only reads what the reserve ledger already recorded.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use sentin8::sdui::page::{AdminPage, AdminUiPage};
use sentin8::sdui::response::AdminUiResponse;
use sentin8::sdui::widget::{
    FormFieldType, FormMethod, SduiWidget, TextAlign, WidgetCard, WidgetDataTable,
    WidgetDataTableColumn, WidgetForm, WidgetFormField, WidgetText, WidgetTextType,
};
use sqlx::Row;
use uuid::Uuid;

use crate::handlers::AppState;

/// Scopes that may open the reserve operator surface.
const READ_SCOPES: &[&str] = &[
    "chain8:reserve:checks:read",
    "chain8:reserve:attestations:read",
];

/// Authorize any one of the given Shield actions after identity verification.
async fn authorize_any(
    state: &AppState,
    headers: &HeaderMap,
    actions: &[&str],
) -> Result<crate::auth::AuthContext, (StatusCode, String)> {
    let a = crate::auth::verify(&state.workload_registry, &state.config, headers).await?;
    let mut last = None;
    for action in actions {
        match crate::policy::require(
            &state.policy,
            &a,
            headers,
            sentin8::shield::EvalTarget::new(*action),
        )
        .await
        {
            Ok(_) => return Ok(a),
            Err(error) => last = Some(error),
        }
    }
    Err(last.unwrap_or((
        StatusCode::FORBIDDEN,
        "missing a chain8:reserve read scope".into(),
    )))
}

/// Set the transaction-local tenant context on a connection.
pub async fn set_tenant_context(
    conn: &mut sqlx::PgConnection,
    env_id: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT sentin8_set_tenant_context($1)")
        .bind(env_id)
        .execute(conn)
        .await
        .map(|_| ())
}

fn db_err() -> (StatusCode, String) {
    (StatusCode::INTERNAL_SERVER_ERROR, "database error".into())
}

fn int_value(value: &serde_json::Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
}

fn text_value(value: &serde_json::Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn col(key: &str, label: &str, sortable: bool) -> WidgetDataTableColumn {
    WidgetDataTableColumn {
        key: key.into(),
        label: label.into(),
        sortable,
        width: None,
        format: None,
    }
}

fn table(columns: Vec<WidgetDataTableColumn>, endpoint: &str, empty: &str) -> SduiWidget {
    SduiWidget::DataTable(WidgetDataTable {
        columns,
        data_endpoint: endpoint.into(),
        sortable: true,
        filterable: true,
        page_size: 50,
        empty_message: Some(empty.into()),
        row_link: None,
        row_actions: vec![],
    })
}

fn card(title: &str, body: &str) -> SduiWidget {
    SduiWidget::Card(WidgetCard {
        title: Some(title.into()),
        subtitle: None,
        children: vec![SduiWidget::Text(WidgetText {
            text: body.into(),
            text_type: WidgetTextType::Body,
            align: TextAlign::Left,
            max_lines: None,
        })],
        actions: vec![],
    })
}

/// Parse the valuation form's position lines.
///
/// One position per line: `position_id,class_id,value` (comma or whitespace
/// separated), with an optional fourth token `true`/`false` marking the
/// position encumbered. The class is mandatory: a position that names no
/// registered reserve class used to be defaulted to class zero, so every
/// operator-entered valuation reported a breach no matter what the custodian
/// held.
fn parse_positions(
    value: &serde_json::Value,
) -> Result<Vec<crate::handlers::PositionInput>, (StatusCode, String)> {
    let text = value
        .as_str()
        .or_else(|| value.get("text").and_then(|v| v.as_str()))
        .unwrap_or("");
    let mut positions = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|part| !part.is_empty())
            .collect();
        if parts.len() != 3 && parts.len() != 4 {
            return Err((
                StatusCode::BAD_REQUEST,
                format!(
                    "line {} must be 'position_id,class_id,value[,encumbered]'",
                    index + 1
                ),
            ));
        }
        let parse = |label: &str, raw: &str| {
            raw.trim().parse::<i64>().map_err(|_| {
                (
                    StatusCode::BAD_REQUEST,
                    format!("line {}: {label} must be an integer", index + 1),
                )
            })
        };
        let encumbered = match parts.get(3) {
            None => false,
            Some(raw) => raw.trim().parse::<bool>().map_err(|_| {
                (
                    StatusCode::BAD_REQUEST,
                    format!("line {}: encumbered must be true or false", index + 1),
                )
            })?,
        };
        positions.push(crate::handlers::PositionInput {
            position_id: parse("position id", parts[0])?,
            asset_class: parse("class id", parts[1])?,
            value: parse("value", parts[2])?,
            encumbered,
        });
    }
    if positions.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "at least one position line is required".to_string(),
        ));
    }
    Ok(positions)
}

fn form_field(
    key: &str,
    label: &str,
    field_type: FormFieldType,
    required: bool,
    placeholder: Option<&str>,
    help_text: Option<&str>,
) -> WidgetFormField {
    WidgetFormField {
        key: key.into(),
        label: label.into(),
        field_type,
        required,
        placeholder: placeholder.map(Into::into),
        default_value: None,
        options: None,
        validation: None,
        width: None,
        help_text: help_text.map(Into::into),
        visible_if: None,
    }
}

/// `GET /v1/admin/ui/{page}` - SDUI page definitions for the reserve surface.
///
/// # Errors
///
/// Returns `403` when the caller holds no reserve read scope and `404` for an
/// unknown page route.
#[utoipa::path(
    get,
    path = "/v1/admin/ui/{page}",
    params(("page" = String, Path, description = "Admin UI page route")),
    responses(
        (status = 200, description = "SDUI page definition", body = sentin8::sdui::AdminUiResponse),
        (status = 403, description = "Caller lacks a chain8:reserve read scope"),
        (status = 404, description = "Unknown page")
    ),
    security(("chain8:reserve:checks:read" = [])),
    tag = "admin-ui"
)]
pub async fn get_admin_ui(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(page): Path<String>,
) -> Result<Json<AdminUiResponse>, (StatusCode, String)> {
    let _ = authorize_any(&state, &headers, READ_SCOPES).await?;
    // The route is a wildcard (`/v1/admin/ui/{*page}`) so nested page routes
    // such as `valuations/new` resolve; the capture carries a leading slash.
    let page = page.trim_start_matches('/');
    let Some(def) = page_definition(page) else {
        return Err((
            StatusCode::NOT_FOUND,
            format!("Unknown admin UI page: {page}"),
        ));
    };
    Ok(Json(AdminUiResponse::page(def)))
}

/// Resolve one admin page definition, or `None` for an unknown route.
///
/// Pure: no state, no authentication. The handler authorizes and then calls
/// this, and the contract test asserts every registered page resolves.
pub fn page_definition(page: &str) -> Option<AdminUiPage> {
    match page {
        "overview" => Some(
            AdminPage::new("Reserve Overview")
                .widget(card(
                    "Reserve backing",
                    "Chain8:Reserve keeps the qualified custodian positions per asset, pins the \
                 immutable close for an asset-day from the finalized day close, and derives \
                 the daily backing verdict: the reserve must equal or exceed the outstanding \
                 supply on the asset's backing basis (par for a stablecoin, net asset value or \
                 spot value for another type). No asset's surplus offsets another's shortfall.",
                ))
                .widget(table(
                    vec![col("metric", "Metric", true), col("value", "Value", true)],
                    "/overview",
                    "No reserve activity yet.",
                ))
                .build(),
        ),
        "closes" => Some(
            AdminPage::new("Pinned Closes")
                .widget(card(
                    "Immutable closes",
                    "A close pins supply, the per-unit value on the asset's backing basis, \
                 reserved claims, cutoff instant, custody account and the 32-byte state root \
                 at one finalized block height. An identical replay is accepted; different \
                 facts under the same asset-day are refused.",
                ))
                .widget(table(
                    vec![
                        col("asset_id", "Asset", true),
                        col("day", "Day", true),
                        col("currency", "Currency", true),
                        col("height", "Height", true),
                        col("supply", "Supply", true),
                        col("par", "Par", true),
                        col("backing_basis", "Basis", true),
                        col("reserved", "Reserved", true),
                        col("cutoff", "Cutoff", true),
                    ],
                    "/closes",
                    "No close pinned yet.",
                ))
                .build(),
        ),
        "valuations" => Some(
            AdminPage::new("Valuations")
                .widget(card(
                    "Par verdicts",
                    "A valuation recomputes eligible value from unencumbered positions in \
                 the asset's eligible reserve classes and records covered with headroom, \
                 breached with shortfall, or incomplete when evidence is missing. A \
                 duplicate version is refused; a newer version re-derives the verdict.",
                ))
                .widget(table(
                    vec![
                        col("asset_id", "Asset", true),
                        col("day", "Day", true),
                        col("version", "Version", true),
                        col("evidence", "Evidence", true),
                        col("verdict", "Verdict", true),
                        col("shortfall", "Shortfall", true),
                        col("headroom", "Headroom", true),
                        col("eligible_value", "Eligible value", true),
                    ],
                    "/valuations",
                    "No valuation recorded yet.",
                ))
                .build(),
        ),
        "attestations" => Some(
            AdminPage::new("Attestations")
                .widget(card(
                    "Custodian attestations",
                    "An attestation records the evidence reference, its SHA-256 digest and a \
                 secret reference for the custodian credential. The credential value is \
                 never stored or shown.",
                ))
                .widget(table(
                    vec![
                        col("asset_id", "Asset", true),
                        col("day", "Day", true),
                        col("evidence", "Evidence", true),
                        col("credential_ref", "Credential reference", false),
                        col("digest", "Digest", false),
                        col("fetched_at", "Fetched", true),
                    ],
                    "/attestations",
                    "No attestation recorded yet.",
                ))
                .build(),
        ),
        "valuations/new" => Some(
            AdminPage::new("Record Valuation")
                .widget(card(
                    "Valuation entry",
                    "Record a valuation for a pinned asset-day. Eligible value is computed \
                 server-side from the positions supplied against the close's eligible \
                 class set, never from a client-supplied total. A duplicate version is \
                 refused.",
                ))
                .widget(SduiWidget::Form(WidgetForm {
                    fields: vec![
                        form_field(
                            "asset_id",
                            "Asset id",
                            FormFieldType::Number,
                            true,
                            None,
                            None,
                        ),
                        form_field(
                            "day",
                            "Day ordinal",
                            FormFieldType::Number,
                            true,
                            Some("calendar ordinal of the close"),
                            None,
                        ),
                        form_field(
                            "version",
                            "Version",
                            FormFieldType::Number,
                            true,
                            Some("next increasing version"),
                            None,
                        ),
                        form_field(
                            "evidence",
                            "Evidence identity",
                            FormFieldType::Number,
                            true,
                            Some("custodian evidence reference"),
                            None,
                        ),
                        form_field(
                            "positions",
                            "Positions",
                            FormFieldType::Textarea,
                            true,
                            Some("position_id,class_id,value"),
                            Some(
                                "One position per line: position id, reserve class id and \
                             value in reference-currency minor units. The class must be one \
                             of the asset's registered reserve classes. Only unencumbered \
                             positions in the close's eligible class set count.",
                            ),
                        ),
                    ],
                    submit_endpoint: "/v1/admin/valuations".into(),
                    submit_label: "Record valuation".into(),
                    cancel_label: "Cancel".into(),
                    method: FormMethod::Post,
                }))
                .build(),
        ),
        "attestations/new" => Some(
            AdminPage::new("Record Attestation")
                .widget(card(
                    "Attestation entry",
                    "Record the custodian attestation for an asset-day. Supply a credential \
                 REFERENCE, never the credential value itself: the reference is stored \
                 and the value is never held by this service.",
                ))
                .widget(SduiWidget::Form(WidgetForm {
                    fields: vec![
                        form_field(
                            "asset_id",
                            "Asset id",
                            FormFieldType::Number,
                            true,
                            None,
                            None,
                        ),
                        form_field(
                            "day",
                            "Day ordinal",
                            FormFieldType::Number,
                            true,
                            None,
                            None,
                        ),
                        form_field(
                            "evidence",
                            "Evidence identity",
                            FormFieldType::Number,
                            true,
                            None,
                            None,
                        ),
                        form_field(
                            "digest",
                            "Evidence digest",
                            FormFieldType::Text,
                            true,
                            Some("hex SHA-256 of the evidence (64 hex chars)"),
                            None,
                        ),
                        form_field(
                            "credential_ref",
                            "Credential reference",
                            FormFieldType::Text,
                            true,
                            Some("reference such as secrets://custodian/custody-account"),
                            Some("A secret reference, never the credential value."),
                        ),
                    ],
                    submit_endpoint: "/v1/admin/attestations".into(),
                    submit_label: "Record attestation".into(),
                    cancel_label: "Cancel".into(),
                    method: FormMethod::Post,
                }))
                .build(),
        ),
        "classes" => Some(
            AdminPage::new("Reserve Classes")
                .widget(card(
                    "Eligible reserve classes",
                    "Each asset names its reserve classes as rows: a code, a label and whether \
                 the class counts toward par coverage. A pinned close takes the asset's \
                 eligible set from these rows, and a valuation position must name one of \
                 them. Seed the deployment's profile to load the asset registry and its \
                 classes together.",
                ))
                .widget(table(
                    vec![
                        col("asset_id", "Asset", true),
                        col("class_id", "Class", true),
                        col("code", "Code", true),
                        col("label", "Label", true),
                        col("eligible", "Eligible", true),
                    ],
                    "/classes",
                    "No reserve classes registered yet.",
                ))
                .widget(SduiWidget::Form(WidgetForm {
                    fields: vec![],
                    submit_endpoint: "/v1/admin/classes/seed".into(),
                    submit_label: "Seed reserve classes".into(),
                    cancel_label: "Cancel".into(),
                    method: FormMethod::Post,
                }))
                .build(),
        ),
        "settings" => Some(
            AdminPage::new("Reserve Settings")
                .widget(card(
                    "Configuration",
                    "The reserve database comes from CHAIN8_RESERVE_DATABASE_URL. The daily \
                 par check runs on the Sentin8:Cron schedule and reports incomplete closes \
                 rather than inventing a verdict.",
                ))
                .widget(table(
                    vec![col("key", "Setting", true), col("value", "Value", true)],
                    "/settings",
                    "No settings recorded.",
                ))
                .build(),
        ),
        _ => None,
    }
}

/// `GET /v1/admin/overview` - reserve posture counters.
///
/// # Errors
///
/// Returns the caller's authorization or database failure.
#[utoipa::path(
    get,
    path = "/v1/admin/overview",
    responses(
        (status = 200, description = "Reserve posture counters", body = Vec<serde_json::Value>),
        (status = 403, description = "Caller lacks a chain8:reserve read scope")
    ),
    security(("chain8:reserve:checks:read" = [])),
    tag = "admin-ui"
)]
pub async fn admin_overview(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let a = authorize_any(&state, &headers, READ_SCOPES).await?;
    let env_id = a.env_id();
    let mut conn = state.pool.begin().await.map_err(|_| db_err())?;
    set_tenant_context(&mut conn, env_id)
        .await
        .map_err(|_| db_err())?;
    let metrics: Vec<(&str, &str)> = vec![
        (
            "Pinned closes",
            "SELECT count(*)::BIGINT FROM reserve.closes WHERE env_id = $1",
        ),
        (
            "Covered verdicts",
            "SELECT count(*)::BIGINT FROM reserve.valuations WHERE env_id = $1 AND verdict = 'covered'",
        ),
        (
            "Breached verdicts",
            "SELECT count(*)::BIGINT FROM reserve.valuations WHERE env_id = $1 AND verdict = 'breached'",
        ),
        (
            "Incomplete verdicts",
            "SELECT count(*)::BIGINT FROM reserve.valuations WHERE env_id = $1 AND verdict = 'incomplete'",
        ),
        (
            "Attestations",
            "SELECT count(*)::BIGINT FROM reserve.attestations WHERE env_id = $1",
        ),
    ];
    let mut rows = Vec::with_capacity(metrics.len());
    for (metric, sql) in metrics {
        let value: i64 = sqlx::query_scalar(sql)
            .bind(env_id)
            .fetch_one(&mut *conn)
            .await
            .map_err(|_| db_err())?;
        rows.push(serde_json::json!({ "id": metric, "metric": metric, "value": value }));
    }
    conn.commit().await.map_err(|_| db_err())?;
    Ok(Json(serde_json::Value::Array(rows)))
}

/// `GET /v1/admin/closes` - pinned closes.
///
/// # Errors
///
/// Returns the caller's authorization or database failure.
#[utoipa::path(
    get,
    path = "/v1/admin/closes",
    responses(
        (status = 200, description = "Close rows", body = Vec<serde_json::Value>),
        (status = 403, description = "Caller lacks a chain8:reserve read scope")
    ),
    security(("chain8:reserve:checks:read" = [])),
    tag = "admin-ui"
)]
pub async fn admin_closes(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let a = authorize_any(&state, &headers, READ_SCOPES).await?;
    let env_id = a.env_id();
    let mut conn = state.pool.begin().await.map_err(|_| db_err())?;
    set_tenant_context(&mut conn, env_id)
        .await
        .map_err(|_| db_err())?;
    let rows = sqlx::query(
        "SELECT asset_id, day, cutoff, currency, account_id, height, supply, par, \
                backing_basis, reserved \
         FROM reserve.closes WHERE env_id = $1 ORDER BY day DESC, asset_id LIMIT 200",
    )
    .bind(env_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(|_| db_err())?;
    conn.commit().await.map_err(|_| db_err())?;
    let out: Vec<serde_json::Value> = rows
        .iter()
        .map(|row| {
            let asset_id: i64 = row.get("asset_id");
            let day: i32 = row.get("day");
            serde_json::json!({
                "id": format!("{asset_id}:{day}"),
                "asset_id": asset_id,
                "day": day,
                "cutoff": row.get::<i64, _>("cutoff"),
                "currency": row.get::<String, _>("currency"),
                "account_id": row.get::<i64, _>("account_id"),
                "height": row.get::<i64, _>("height"),
                "supply": row.get::<i64, _>("supply"),
                "par": row.get::<i64, _>("par"),
                "backing_basis": row.get::<String, _>("backing_basis"),
                "reserved": row.get::<i64, _>("reserved"),
            })
        })
        .collect();
    Ok(Json(serde_json::Value::Array(out)))
}

/// `GET /v1/admin/valuations` - recorded valuations.
///
/// # Errors
///
/// Returns the caller's authorization or database failure.
#[utoipa::path(
    get,
    path = "/v1/admin/valuations",
    responses(
        (status = 200, description = "Valuation rows", body = Vec<serde_json::Value>),
        (status = 403, description = "Caller lacks a chain8:reserve read scope")
    ),
    security(("chain8:reserve:checks:read" = [])),
    tag = "admin-ui"
)]
pub async fn admin_valuations(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let a = authorize_any(&state, &headers, READ_SCOPES).await?;
    let env_id = a.env_id();
    let mut conn = state.pool.begin().await.map_err(|_| db_err())?;
    set_tenant_context(&mut conn, env_id)
        .await
        .map_err(|_| db_err())?;
    let rows = sqlx::query(
        "SELECT asset_id, day, version, evidence, eligible_value, verdict, shortfall, headroom \
         FROM reserve.valuations WHERE env_id = $1 \
         ORDER BY day DESC, asset_id, version DESC LIMIT 200",
    )
    .bind(env_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(|_| db_err())?;
    conn.commit().await.map_err(|_| db_err())?;
    let out: Vec<serde_json::Value> = rows
        .iter()
        .map(|row| {
            let asset_id: i64 = row.get("asset_id");
            let day: i32 = row.get("day");
            let version: i64 = row.get("version");
            serde_json::json!({
                "id": format!("{asset_id}:{day}:{version}"),
                "asset_id": asset_id,
                "day": day,
                "version": version,
                "evidence": row.get::<i64, _>("evidence"),
                "eligible_value": row.get::<i64, _>("eligible_value"),
                "verdict": row.get::<String, _>("verdict"),
                "shortfall": row.get::<Option<i64>, _>("shortfall"),
                "headroom": row.get::<Option<i64>, _>("headroom"),
            })
        })
        .collect();
    Ok(Json(serde_json::Value::Array(out)))
}

/// `GET /v1/admin/attestations` - custodian attestations.
///
/// # Errors
///
/// Returns the caller's authorization or database failure.
#[utoipa::path(
    get,
    path = "/v1/admin/attestations",
    responses(
        (status = 200, description = "Attestation rows", body = Vec<serde_json::Value>),
        (status = 403, description = "Caller lacks a chain8:reserve read scope")
    ),
    security(("chain8:reserve:attestations:read" = [])),
    tag = "admin-ui"
)]
pub async fn admin_attestations(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let a = authorize_any(&state, &headers, READ_SCOPES).await?;
    let env_id = a.env_id();
    let mut conn = state.pool.begin().await.map_err(|_| db_err())?;
    set_tenant_context(&mut conn, env_id)
        .await
        .map_err(|_| db_err())?;
    let rows = sqlx::query(
        "SELECT attestation_id, asset_id, day, evidence, encode(digest, 'hex') AS digest, \
                credential_ref, fetched_at \
         FROM reserve.attestations WHERE env_id = $1 \
         ORDER BY day DESC, evidence DESC LIMIT 200",
    )
    .bind(env_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(|_| db_err())?;
    conn.commit().await.map_err(|_| db_err())?;
    let out: Vec<serde_json::Value> = rows
        .iter()
        .map(|row| {
            let attestation_id: Uuid = row.get("attestation_id");
            serde_json::json!({
                "id": attestation_id,
                "asset_id": row.get::<i64, _>("asset_id"),
                "day": row.get::<i32, _>("day"),
                "evidence": row.get::<i64, _>("evidence"),
                "digest": row.get::<String, _>("digest"),
                "credential_ref": row.get::<String, _>("credential_ref"),
                "fetched_at": row
                    .get::<chrono::DateTime<chrono::Utc>, _>("fetched_at")
                    .to_rfc3339(),
            })
        })
        .collect();
    Ok(Json(serde_json::Value::Array(out)))
}

/// `GET /v1/admin/classes` - the asset's registered reserve classes.
///
/// # Errors
///
/// Returns the caller's authorization or database failure.
#[utoipa::path(
    get,
    path = "/v1/admin/classes",
    responses(
        (status = 200, description = "Reserve class rows", body = Vec<serde_json::Value>),
        (status = 403, description = "Caller lacks a chain8:reserve read scope")
    ),
    security(("chain8:reserve:checks:read" = [])),
    tag = "admin-ui"
)]
pub async fn admin_classes(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let a = authorize_any(&state, &headers, READ_SCOPES).await?;
    let env_id = a.env_id();
    let mut conn = state.pool.begin().await.map_err(|_| db_err())?;
    set_tenant_context(&mut conn, env_id)
        .await
        .map_err(|_| db_err())?;
    let rows = sqlx::query(
        "SELECT asset_id, class_id, code, label, eligible FROM reserve.classes \
         WHERE env_id = $1 ORDER BY asset_id, class_id LIMIT 200",
    )
    .bind(env_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(|_| db_err())?;
    conn.commit().await.map_err(|_| db_err())?;
    let out: Vec<serde_json::Value> = rows
        .iter()
        .map(|row| {
            let asset_id: i64 = row.get("asset_id");
            let class_id: i64 = row.get("class_id");
            serde_json::json!({
                "id": format!("{asset_id}:{class_id}"),
                "asset_id": asset_id,
                "class_id": class_id,
                "code": row.get::<String, _>("code"),
                "label": row.get::<String, _>("label"),
                "eligible": row.get::<bool, _>("eligible"),
            })
        })
        .collect();
    Ok(Json(serde_json::Value::Array(out)))
}

/// `POST /v1/admin/classes/seed` - load the deployment reserve-class profile.
///
/// Applies the embedded profile idempotently: a class already registered is
/// left as the operator left it.
///
/// # Errors
///
/// Returns a validation or authorization refusal, or redirects to the classes
/// list.
#[utoipa::path(
    post,
    path = "/v1/admin/classes/seed",
    request_body = serde_json::Value,
    responses(
        (status = 200, description = "Reserve profile applied (SDUI redirect)", body = sentin8::sdui::AdminUiResponse),
        (status = 400, description = "Invalid reserve profile"),
        (status = 403, description = "Caller lacks chain8:reserve:checks:write")
    ),
    security(("chain8:reserve:checks:write" = [])),
    tag = "admin-ui"
)]
pub async fn admin_seed_classes(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(_body): Json<serde_json::Value>,
) -> Result<Json<AdminUiResponse>, (StatusCode, String)> {
    let a = authorize_any(&state, &headers, &["chain8:reserve:checks:write"]).await?;
    let profile = crate::seed::profile().map_err(|error| (StatusCode::BAD_REQUEST, error))?;
    let inserted = crate::seed::apply(&state.pool, a.env_id(), &profile)
        .await
        .map_err(|_| db_err())?;
    tracing::info!(
        env_id = %a.env_id(),
        classes = inserted,
        "reserve: deployment reserve-class profile applied"
    );
    Ok(Json(AdminUiResponse::redirect("classes")))
}

/// `GET /v1/admin/settings` - read-only reserve posture.
///
/// # Errors
///
/// Returns the caller's authorization refusal.
#[utoipa::path(
    get,
    path = "/v1/admin/settings",
    responses(
        (status = 200, description = "Reserve posture rows", body = Vec<serde_json::Value>),
        (status = 403, description = "Caller lacks a chain8:reserve read scope")
    ),
    security(("chain8:reserve:checks:read" = [])),
    tag = "admin-ui"
)]
pub async fn admin_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let a = authorize_any(&state, &headers, READ_SCOPES).await?;
    let rows = vec![
        serde_json::json!({
            "id": "environment",
            "key": "Environment",
            "value": a.env_id().to_string(),
        }),
        serde_json::json!({
            "id": "par_test",
            "key": "Daily par test",
            "value": "per asset at the day-close block height; no cross-asset offset",
        }),
        serde_json::json!({
            "id": "credential",
            "key": "Custodian credential",
            "value": "secret reference only - the credential value is never stored",
        }),
    ];
    Ok(Json(serde_json::Value::Array(rows)))
}

/// `POST /v1/admin/valuations` - record a valuation from the admin form.
///
/// # Errors
///
/// Returns a validation or authorization refusal, or redirects to the
/// valuations list.
#[utoipa::path(
    post,
    path = "/v1/admin/valuations",
    request_body = serde_json::Value,
    responses(
        (status = 200, description = "Valuation recorded (SDUI redirect)", body = sentin8::sdui::AdminUiResponse),
        (status = 400, description = "Invalid valuation fields"),
        (status = 403, description = "Caller lacks chain8:reserve:checks:write"),
        (status = 404, description = "Close not found"),
        (status = 409, description = "Duplicate version")
    ),
    security(("chain8:reserve:checks:write" = [])),
    tag = "admin-ui"
)]
pub async fn admin_record_valuation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<AdminUiResponse>, (StatusCode, String)> {
    let asset_id = int_value(&body["asset_id"]).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            "asset_id must be an integer".to_string(),
        )
    })?;
    let day = int_value(&body["day"]).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            "day must be an integer".to_string(),
        )
    })?;
    let version = int_value(&body["version"]).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            "version must be an integer".to_string(),
        )
    })?;
    let evidence = int_value(&body["evidence"]).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            "evidence must be an integer".to_string(),
        )
    })?;
    let positions = parse_positions(&body["positions"])?;
    let request = crate::handlers::ValuationRequest {
        asset_id,
        day: i32::try_from(day)
            .map_err(|_| (StatusCode::BAD_REQUEST, "day out of range".to_string()))?,
        version,
        evidence,
        positions,
    };
    let _ = crate::handlers::record_valuation(State(state), headers, Json(request)).await?;
    Ok(Json(AdminUiResponse::redirect("valuations")))
}

/// `POST /v1/admin/attestations` - record an attestation from the admin form.
///
/// # Errors
///
/// Returns a validation or authorization refusal, or redirects to the
/// attestations list.
#[utoipa::path(
    post,
    path = "/v1/admin/attestations",
    request_body = serde_json::Value,
    responses(
        (status = 200, description = "Attestation recorded (SDUI redirect)", body = sentin8::sdui::AdminUiResponse),
        (status = 400, description = "Invalid attestation fields"),
        (status = 403, description = "Caller lacks chain8:reserve:checks:write")
    ),
    security(("chain8:reserve:checks:write" = [])),
    tag = "admin-ui"
)]
pub async fn admin_record_attestation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<AdminUiResponse>, (StatusCode, String)> {
    let asset_id = int_value(&body["asset_id"]).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            "asset_id must be an integer".to_string(),
        )
    })?;
    let day = int_value(&body["day"]).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            "day must be an integer".to_string(),
        )
    })?;
    let evidence = int_value(&body["evidence"]).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            "evidence must be an integer".to_string(),
        )
    })?;
    let digest = text_value(&body["digest"])
        .ok_or_else(|| (StatusCode::BAD_REQUEST, "digest is required".to_string()))?;
    let credential_ref = text_value(&body["credential_ref"]).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            "credential_ref is required".to_string(),
        )
    })?;
    let request = crate::handlers::AttestationRequest {
        asset_id,
        day: i32::try_from(day)
            .map_err(|_| (StatusCode::BAD_REQUEST, "day out of range".to_string()))?,
        evidence,
        digest,
        credential_ref,
    };
    let _ = crate::handlers::record_attestation(State(state), headers, Json(request)).await?;
    Ok(Json(AdminUiResponse::redirect("attestations")))
}
