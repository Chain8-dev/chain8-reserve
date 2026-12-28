// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Chain8:Reserve
// SPDX-License-Identifier: Apache-2.0

//! OpenAPI document for Chain8:Reserve.

use crate::admin_ui;
use crate::handlers;
use utoipa::OpenApi;

/// The reserve service's HTTP contract.
#[derive(OpenApi)]
#[openapi(
    paths(
        handlers::health,
        handlers::par_check,
        handlers::record_valuation,
        handlers::latest_attestation,
        handlers::pin_close,
        handlers::record_attestation,
        handlers::run_schedule,
        admin_ui::get_admin_ui,
        admin_ui::admin_overview,
        admin_ui::admin_closes,
        admin_ui::admin_valuations,
        admin_ui::admin_record_valuation,
        admin_ui::admin_attestations,
        admin_ui::admin_record_attestation,
        admin_ui::admin_classes,
        admin_ui::admin_seed_classes,
        admin_ui::admin_settings,
    ),
    components(schemas(
        handlers::HealthBuild,
        handlers::VerdictView,
        handlers::PositionInput,
        handlers::ValuationRequest,
        handlers::PinCloseRequest,
        handlers::AttestationRequest,
    )),
    tags(
        (name = "reserve", description = "Chain8:Reserve - reserve ledger and daily par test"),
        (name = "meta", description = "Liveness"),
        (name = "admin-ui", description = "SDUI admin UI"),
    )
)]
pub struct ReserveOpenApi;
