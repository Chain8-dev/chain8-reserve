// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Chain8:Reserve
// SPDX-License-Identifier: Apache-2.0

//! Axum server setup for Chain8:Reserve - state binding and routes.

use crate::handlers::{self, AppState};
use axum::routing::{get, post};

/// Build the reserve service state from the shell core.
pub async fn build_state(core: sentin8::shell::ServiceCore) -> anyhow::Result<AppState> {
    let config = crate::config::ReserveConfig::from_env();
    let workload_registry = match sentin8::auth::workload_registry::WorkloadMap::boot_load(
        "chain8:reserve",
    )
    .await
    {
        Ok(map) => map,
        Err(error) => {
            tracing::warn!(%error, "reserve: workload registry unavailable at boot - certificate fallback fails closed");
            sentin8::auth::workload_registry::WorkloadMap::boot_load_empty("chain8:reserve")
        }
    };
    Ok(AppState {
        config: std::sync::Arc::new(config),
        pool: core.pool.clone(),
        policy: core.admin.policy.clone(),
        workload_registry,
    })
}

/// Add reserve routes onto the shell router.
pub fn routes(router: axum::Router<AppState>) -> axum::Router<AppState> {
    router
        .route("/v1/health", get(handlers::health))
        .route("/v1/par-checks", get(handlers::par_check))
        .route("/v1/valuations", post(handlers::record_valuation))
        .route("/v1/attestations/latest", get(handlers::latest_attestation))
        .route("/v1/closes", post(handlers::pin_close))
        .route("/v1/attestations", post(handlers::record_attestation))
        .route("/v1/internal/schedules/run", post(handlers::run_schedule))
        // ── Operator surface (SDUI, DESIGN.md §4) ─────────────────────
        .route("/v1/admin/ui/{*page}", get(crate::admin_ui::get_admin_ui))
        .route("/v1/admin/overview", get(crate::admin_ui::admin_overview))
        .route("/v1/admin/closes", get(crate::admin_ui::admin_closes))
        .route(
            "/v1/admin/valuations",
            get(crate::admin_ui::admin_valuations).post(crate::admin_ui::admin_record_valuation),
        )
        .route(
            "/v1/admin/attestations",
            get(crate::admin_ui::admin_attestations)
                .post(crate::admin_ui::admin_record_attestation),
        )
        .route("/v1/admin/classes", get(crate::admin_ui::admin_classes))
        .route(
            "/v1/admin/classes/seed",
            post(crate::admin_ui::admin_seed_classes),
        )
        .route("/v1/admin/settings", get(crate::admin_ui::admin_settings))
}
