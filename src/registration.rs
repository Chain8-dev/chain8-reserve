// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Chain8:Reserve
// SPDX-License-Identifier: Apache-2.0

//! Service self-registration data for Chain8:Reserve.

use sentin8::registration::{
    AdminScope, AdminUi, AdminUiPage, ErrorCode, M2mGrant, PgRole, PolicySetDecl, Registration,
    SqlMigration,
};

const PG_ROLES: &[PgRole] = &[PgRole {
    scope: "chain8:reserve:read,chain8:reserve:write",
    role: "chain8_reserve_service",
    bypass_rls: false,
    database: "chain8",
    cross_schema_grants: &[],
}];

const M2M_GRANTS: &[M2mGrant] = &[
    M2mGrant {
        workload: "chain8:reserve",
        scopes: &[
            "sentin8:bus:produce",
            "sentin8:bus:consume",
            "sentin8:stat:measure",
            "chain8:reserve:admin",
        ],
    },
    M2mGrant {
        workload: "reserve",
        scopes: &[
            "sentin8:bus:produce",
            "sentin8:bus:consume",
            "sentin8:stat:measure",
            "chain8:reserve:admin",
        ],
    },
    M2mGrant {
        workload: "reserve-audit",
        scopes: &["sentin8:sys:audit:write"],
    },
    M2mGrant {
        workload: "chain8:reserve-policy",
        scopes: &["sentin8:bus:consume", "sentin8:stat:measure"],
    },
    M2mGrant {
        workload: "reserve-policy",
        scopes: &["sentin8:stat:measure"],
    },
    M2mGrant {
        workload: "chain8-reserve-tls",
        scopes: &["sentin8:sys:instances:read"],
    },
];

const ADMIN_SCOPES: &[AdminScope] = &[
    AdminScope::Typed {
        role: "chain8:reserve:admin",
        scope: "chain8:reserve:checks:read",
    },
    AdminScope::Typed {
        role: "chain8:reserve:admin",
        scope: "chain8:reserve:checks:write",
    },
    AdminScope::Typed {
        role: "chain8:reserve:admin",
        scope: "chain8:reserve:attestations:read",
    },
];

const SCOPE_MIRROR_POLICIES: &str = "permit(principal, action == Action::\"chain8:reserve:checks:read\", resource) when { principal.scopes.contains(\"chain8:reserve:checks:read\") };\npermit(principal, action == Action::\"chain8:reserve:checks:read\", resource) when { principal.scopes.contains(\"sentin8:sys:admin\") };\npermit(principal, action == Action::\"chain8:reserve:checks:write\", resource) when { principal.scopes.contains(\"chain8:reserve:checks:write\") };\npermit(principal, action == Action::\"chain8:reserve:checks:write\", resource) when { principal.scopes.contains(\"sentin8:sys:admin\") };\npermit(principal, action == Action::\"chain8:reserve:attestations:read\", resource) when { principal.scopes.contains(\"chain8:reserve:attestations:read\") };\npermit(principal, action == Action::\"chain8:reserve:attestations:read\", resource) when { principal.scopes.contains(\"sentin8:sys:admin\") };\npermit(principal, action == Action::\"chain8:reserve:schedules:write\", resource) when {{ principal.scopes.contains(\"chain8:reserve:schedules:write\") }};\npermit(principal, action == Action::\"chain8:reserve:schedules:write\", resource) when {{ principal.scopes.contains(\"sentin8:sys:admin\") }};\n";

const ADMIN_UI_PAGES: &[AdminUiPage] = &[
    AdminUiPage {
        route: "overview",
        label: "Overview",
        ui_endpoint: "/v1/admin/ui/overview",
        data_endpoint: "/v1/admin/overview",
        icon: "0xe1b1",
    },
    AdminUiPage {
        route: "closes",
        label: "Pinned Closes",
        ui_endpoint: "/v1/admin/ui/closes",
        data_endpoint: "/v1/admin/closes",
        icon: "0xe8b5",
    },
    AdminUiPage {
        route: "valuations",
        label: "Valuations",
        ui_endpoint: "/v1/admin/ui/valuations",
        data_endpoint: "/v1/admin/valuations",
        icon: "0xe8c8",
    },
    AdminUiPage {
        route: "attestations",
        label: "Attestations",
        ui_endpoint: "/v1/admin/ui/attestations",
        data_endpoint: "/v1/admin/attestations",
        icon: "0xe263",
    },
    AdminUiPage {
        route: "classes",
        label: "Reserve Classes",
        ui_endpoint: "/v1/admin/ui/classes",
        data_endpoint: "/v1/admin/classes",
        icon: "0xe2c8",
    },
    AdminUiPage {
        route: "settings",
        label: "Settings",
        ui_endpoint: "/v1/admin/ui/settings",
        data_endpoint: "/v1/admin/settings",
        icon: "0xe57f",
    },
];

/// The admin UI page routes this service publishes (contract-test input).
#[allow(dead_code)]
pub fn admin_ui_pages() -> Vec<&'static str> {
    ADMIN_UI_PAGES.iter().map(|page| page.route).collect()
}

const POLICIES: &[PolicySetDecl] = &[PolicySetDecl {
    policy_set_name: "scope-mirror",
    description:
        "Action-granular scope permits for chain8:reserve over the live effective scope set.",
    policies: SCOPE_MIRROR_POLICIES,
    schema: None,
    mode: "enforced",
    default_enabled: true,
}];

const ERROR_CODES: &[ErrorCode] = &[ErrorCode {
    enum_name: "Invalid",
    error_code: "chain8.reserve.invalid",
    status_code: 400,
}];

const SQL_1_INIT: &str = include_str!("../sql/init.sql");

/// Static service identity used by registration and drift tests.
#[allow(dead_code)]
pub fn service_info() -> (&'static str, &'static str, &'static str, &'static str) {
    (
        "chain8:reserve",
        "chain8-reserve",
        "/v1/health",
        "/openapi.json",
    )
}

/// Print the registration JSON for a requested section.
pub fn print(section: Option<String>) -> anyhow::Result<()> {
    #[cfg(not(test))]
    let dump: fn() -> serde_json::Value = crate::OPENAPI_DUMP;
    #[cfg(test)]
    let dump: fn() -> serde_json::Value = || serde_json::Value::Null;

    let reg = Registration {
        service_type: "chain8:reserve",
        subdomain: "chain8-reserve",
        exposure: "internal",
        health_path: "/v1/health",
        admin_scopes: ADMIN_SCOPES,
        error_codes: ERROR_CODES,
        consent_providers: &[],
        consent_flows: &[],
        admin_ui: Some(AdminUi {
            label: "Reserve",
            icon: "0xe1b1",
            service_flag: "chain8:reserve",
            pages: ADMIN_UI_PAGES,
        }),
        sql_migrations: vec![SqlMigration {
            version: 1,
            name: "init",
            sql: SQL_1_INIT,
        }],
        pg_roles: PG_ROLES,
        policies: POLICIES,
        relations: &[],
        event_triggers: &[],
        schedules: &[],
        audit_findings: None,
        service_actions: None,
        m2m_grants: Some(M2M_GRANTS),
        openapi_url: "/openapi.json",
        openapi: dump,
    };
    sentin8::registration::print_registration(section, &reg, dump)
}
