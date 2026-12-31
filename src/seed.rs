// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Chain8:Reserve
// SPDX-License-Identifier: Apache-2.0

//! Deployment reserve-class profile (`DESIGN.md` §3 - configuration).
//!
//! The eligible reserve classes of an asset are registry rows, not code. A
//! deployment loads its profile from this service's embedded seed file through
//! the operator surface; a second jurisdiction or a second asset is another
//! profile row, never a release.
//!
//! The seed file is data: [`SEED_PROFILE`] is compiled in so an operator can
//! apply it from a fresh environment with no file on disk, and the apply is
//! idempotent so an operator's later edits survive a re-seed.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The embedded deployment profile (asset ids and their reserve classes).
pub const SEED_PROFILE: &str = include_str!("../seed/profile.json");

/// One reserve class in the deployment profile.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SeedClass {
    /// Class identifier, unique per asset.
    pub class_id: i64,
    /// Stable class code.
    pub code: String,
    /// Human-readable label.
    pub label: String,
    /// Whether the class counts toward the asset's par coverage.
    #[serde(default = "default_eligible")]
    pub eligible: bool,
}

fn default_eligible() -> bool {
    true
}

/// One asset's reserve classes in the deployment profile.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SeedAsset {
    /// Asset identifier the classes belong to.
    pub asset_id: i64,
    /// Asset code, for the operator's reference only.
    #[serde(default)]
    pub code: String,
    /// The asset type: the rule-profile row the mechanism reads.
    #[serde(default = "default_type")]
    pub asset_type: String,
    /// Backing basis: `par`, `nav` or `quantity`.
    #[serde(default = "default_basis")]
    pub backing_basis: String,
    /// Redemption basis: `par`, `nav`, `in_kind` or `none`.
    #[serde(default = "default_basis")]
    pub redemption_basis: String,
    /// Mint evidence: `fiat_posting`, `subscription`, `custody_attestation`
    /// or `in_kind_deposit`.
    #[serde(default = "default_evidence")]
    pub mint_evidence: String,
    /// Whether an issuer-declared distribution is permitted.
    #[serde(default)]
    pub income_allowed: bool,
    /// Unit denomination (0..18).
    #[serde(default)]
    pub decimals: i64,
    /// The asset's reserve classes.
    pub classes: Vec<SeedClass>,
}

fn default_type() -> String {
    "stablecoin".into()
}

fn default_basis() -> String {
    "par".into()
}

fn default_evidence() -> String {
    "fiat_posting".into()
}

/// The deployment reserve profile.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SeedProfile {
    /// Assets and their classes.
    pub assets: Vec<SeedAsset>,
}

/// Parse the embedded deployment profile.
///
/// # Errors
/// Returns a message when the embedded profile is not a valid profile.
pub fn profile() -> Result<SeedProfile, String> {
    parse(SEED_PROFILE)
}

/// Parse one profile document.
///
/// # Errors
/// Returns a message when the document does not decode, or when two classes of
/// one asset share an id or a code.
pub fn parse(json: &str) -> Result<SeedProfile, String> {
    let profile: SeedProfile =
        serde_json::from_str(json).map_err(|error| format!("invalid reserve profile: {error}"))?;
    for asset in &profile.assets {
        if asset.asset_id <= 0 {
            return Err("reserve profile: asset_id must be positive".into());
        }
        if asset.asset_type.trim().is_empty() {
            return Err(format!(
                "reserve profile: asset {} needs an asset type",
                asset.asset_id
            ));
        }
        if !matches!(asset.backing_basis.as_str(), "par" | "nav" | "quantity") {
            return Err(format!(
                "reserve profile: asset {} backing basis must be par, nav or quantity",
                asset.asset_id
            ));
        }
        if !matches!(
            asset.redemption_basis.as_str(),
            "par" | "nav" | "in_kind" | "none"
        ) {
            return Err(format!(
                "reserve profile: asset {} redemption basis must be par, nav, in_kind or none",
                asset.asset_id
            ));
        }
        if !matches!(
            asset.mint_evidence.as_str(),
            "fiat_posting" | "subscription" | "custody_attestation" | "in_kind_deposit"
        ) {
            return Err(format!(
                "reserve profile: asset {} mint evidence is not a declared kind",
                asset.asset_id
            ));
        }
        if !(0..=18).contains(&asset.decimals) {
            return Err(format!(
                "reserve profile: asset {} decimals must be between 0 and 18",
                asset.asset_id
            ));
        }
        let mut ids = std::collections::BTreeSet::new();
        let mut codes = std::collections::BTreeSet::new();
        for class in &asset.classes {
            if class.class_id <= 0 {
                return Err(format!(
                    "reserve profile: asset {} has a non-positive class_id",
                    asset.asset_id
                ));
            }
            if class.code.trim().is_empty() || class.label.trim().is_empty() {
                return Err(format!(
                    "reserve profile: asset {} class {} needs a code and a label",
                    asset.asset_id, class.class_id
                ));
            }
            if !ids.insert(class.class_id) || !codes.insert(class.code.as_str()) {
                return Err(format!(
                    "reserve profile: asset {} repeats a class id or code",
                    asset.asset_id
                ));
            }
        }
        if asset.classes.is_empty() {
            return Err(format!(
                "reserve profile: asset {} names no reserve classes",
                asset.asset_id
            ));
        }
    }
    if profile.assets.is_empty() {
        return Err("reserve profile: no assets".into());
    }
    Ok(profile)
}

/// Apply one profile to an env's reserve class registry. Idempotent: a class
/// already present is left untouched, so an operator's edits are not reset.
///
/// # Errors
/// Returns the database error text when an insert fails.
pub async fn apply(
    pool: &sqlx::PgPool,
    env_id: Uuid,
    profile: &SeedProfile,
) -> Result<usize, sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT sentin8_set_tenant_context($1)")
        .bind(env_id)
        .execute(&mut *tx)
        .await?;
    let mut inserted = 0usize;
    for asset in &profile.assets {
        sqlx::query(
            "INSERT INTO reserve.asset_types \
             (env_id, asset_id, asset_type, backing_basis, redemption_basis, mint_evidence, income_allowed, decimals) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8) \
             ON CONFLICT (env_id, asset_id) DO NOTHING",
        )
        .bind(env_id)
        .bind(asset.asset_id)
        .bind(asset.asset_type.trim())
        .bind(&asset.backing_basis)
        .bind(&asset.redemption_basis)
        .bind(&asset.mint_evidence)
        .bind(asset.income_allowed)
        .bind(asset.decimals)
        .execute(&mut *tx)
        .await?;
        for class in &asset.classes {
            inserted += sqlx::query(
                "INSERT INTO reserve.classes \
                 (env_id, asset_id, class_id, code, label, eligible) \
                 VALUES ($1, $2, $3, $4, $5, $6) \
                 ON CONFLICT (env_id, asset_id, class_id) DO NOTHING",
            )
            .bind(env_id)
            .bind(asset.asset_id)
            .bind(class.class_id)
            .bind(class.code.trim())
            .bind(class.label.trim())
            .bind(class.eligible)
            .execute(&mut *tx)
            .await?
            .rows_affected() as usize;
        }
    }
    tx.commit().await?;
    Ok(inserted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_profile_parses() {
        let profile = profile().expect("embedded profile is valid");
        assert!(!profile.assets.is_empty());
        assert!(profile.assets.iter().all(|a| !a.classes.is_empty()));
    }

    #[test]
    fn duplicate_class_ids_are_refused() {
        let json = r#"{"assets":[{"asset_id":1,"classes":[
            {"class_id":1,"code":"a","label":"A"},
            {"class_id":1,"code":"b","label":"B"}
        ]}]}"#;
        assert!(parse(json).is_err());
    }

    #[test]
    fn an_asset_without_classes_is_refused() {
        let json = r#"{"assets":[{"asset_id":1,"classes":[]}]}"#;
        assert!(parse(json).is_err());
    }

    fn asset_json(overrides: &str) -> String {
        format!(
            r#"{{"assets":[{{"asset_id":1,"asset_type":"stablecoin","backing_basis":"par",
                "redemption_basis":"par","mint_evidence":"fiat_posting",{overrides}
                "classes":[{{"class_id":1,"code":"a","label":"A"}}]}}]}}"#
        )
    }

    #[test]
    fn the_embedded_profile_carries_the_stablecoin_type_rule() {
        let profile = profile().expect("embedded profile is valid");
        let row = &profile.assets[0];
        assert_eq!(row.asset_type, "stablecoin");
        assert_eq!(row.backing_basis, "par");
        assert_eq!(row.redemption_basis, "par");
        assert_eq!(row.mint_evidence, "fiat_posting");
        assert!(!row.income_allowed);
        assert_eq!(row.decimals, 0);
    }

    #[test]
    fn a_profile_with_an_unknown_type_basis_is_refused() {
        for overrides in [r#""decimals":19,"#, r#""asset_type":"","#] {
            assert!(
                parse(&asset_json(overrides)).is_err(),
                "{overrides} is refused"
            );
        }
        // The basis fields themselves are checked against the declared values.
        for (field, value) in [
            ("backing_basis", "spot"),
            ("redemption_basis", "at_maturity"),
            ("mint_evidence", "posting"),
        ] {
            let json = format!(
                r#"{{"assets":[{{"asset_id":1,"{field}":"{value}","classes":[
                    {{"class_id":1,"code":"a","label":"A"}}]}}]}}"#
            );
            assert!(parse(&json).is_err(), "{field}={value} is refused");
        }
    }

    #[test]
    fn an_asset_row_defaults_to_the_stablecoin_type_rule() {
        let json = r#"{"assets":[{"asset_id":1,"classes":[
            {"class_id":1,"code":"a","label":"A"}]}]}"#;
        let profile = parse(json).expect("a row without type fields parses");
        let row = &profile.assets[0];
        assert_eq!(row.asset_type, "stablecoin");
        assert_eq!(row.backing_basis, "par");
        assert_eq!(row.redemption_basis, "par");
        assert_eq!(row.mint_evidence, "fiat_posting");
        assert!(!row.income_allowed);
        assert_eq!(row.decimals, 0);
    }
}
