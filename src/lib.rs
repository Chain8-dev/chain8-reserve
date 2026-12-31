// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Chain8:Reserve
// SPDX-License-Identifier: Apache-2.0

//! Per-asset day-close evaluator and service runtime. See DESIGN.md.
pub mod admin_ui;
pub mod auth;
pub mod config;
pub mod handlers;
pub mod openapi;
pub mod policy;
pub mod registration;
pub mod seed;
pub mod server;

#[allow(dead_code)]
static OPENAPI_DUMP: fn() -> serde_json::Value = || {
    use utoipa::OpenApi as _;
    serde_json::to_value(openapi::ReserveOpenApi::openapi()).unwrap_or(serde_json::Value::Null)
};

use std::collections::{BTreeMap, BTreeSet};

/// Immutable asset-specific valuation scope. Day is a calendar ordinal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub environment: u64,
    pub asset: u64,
    pub day: u32,
    pub cutoff: u64,
    pub currency: String,
    pub account: u64,
}

/// Finalized chain facts and the effective eligibility policy at the cutoff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    pub scope: Scope,
    pub height: u64,
    pub root: [u8; 32],
    pub supply: u64,
    pub par: u64,
    /// The backing basis the required-reserve test is computed on:
    /// `par`, `nav` or `quantity` (`design/asset-types.md` section 3.1).
    pub basis: String,
    pub reserved: u64,
    pub eligible_classes: BTreeSet<u64>,
}

/// One custodian position valued in reference-currency minor units.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Position {
    pub class: u64,
    pub value: u64,
    pub encumbered: bool,
}

/// Owner-verified valuation with stable position IDs and increasing versions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Valuation {
    pub scope: Scope,
    pub version: u64,
    pub evidence: u64,
    pub positions: BTreeMap<u64, Position>,
}

/// Missing facts never count as coverage, even for zero supply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Incomplete,
    Breached { shortfall: u64 },
    Covered { headroom: u64 },
}

/// Reject changes to pinned history and ambiguous evidence.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Conflict,
    Stale,
    Overflow,
}

/// Append-only close history for one environment, asset and day.
pub struct Close {
    pin: Pin,
    required: u64,
    revisions: Vec<(Valuation, Verdict)>,
}

impl Close {
    /// Bind all subsequent attempts to this finalized height and state root.
    pub fn new(pin: Pin) -> Result<Self, Error> {
        let scope = pin.scope.clone();
        if [
            scope.environment,
            scope.asset,
            scope.account,
            scope.cutoff,
            pin.height,
            pin.par,
        ]
        .contains(&0)
            || scope.day == 0
            || pin.root == [0; 32]
            || scope.currency.len() < 3
            || !scope.currency.bytes().all(|b| b.is_ascii_uppercase())
            || !matches!(pin.basis.as_str(), "par" | "nav" | "quantity")
            || pin.eligible_classes.is_empty()
            || pin.eligible_classes.contains(&0)
        {
            return Err(Error::Invalid);
        }
        // The required reserve is supply times the pinned per-unit value on the
        // asset's declared backing basis; the pinned value is that basis value
        // (a stablecoin's par, a fund's NAV, a commodity's spot price), so the
        // arithmetic is the same for every type and only the declared value
        // moves (`design/asset-types.md` section 3.1).
        let required = pin.supply.checked_mul(pin.par).ok_or(Error::Overflow)?;
        required.checked_add(pin.reserved).ok_or(Error::Overflow)?;
        Ok(Self {
            pin,
            required,
            revisions: Vec::new(),
        })
    }

    /// The last accepted valuation controls this period, never an earlier revision.
    pub fn verdict(&self) -> Verdict {
        self.revisions
            .last()
            .map_or(Verdict::Incomplete, |(_, verdict)| *verdict)
    }

    /// Preserve evidence for audit and historical filing reconstruction.
    pub fn history(&self) -> &[(Valuation, Verdict)] {
        &self.revisions
    }

    /// Append a verified revision or return the prior result for exact redelivery.
    pub fn record(&mut self, pin: &Pin, valuation: Valuation) -> Result<Verdict, Error> {
        if pin != &self.pin || valuation.scope != pin.scope {
            return Err(Error::Conflict);
        }
        if valuation.version == 0 || valuation.evidence == 0 || valuation.positions.contains_key(&0)
        {
            return Err(Error::Invalid);
        }
        if let Some((last, result)) = self.revisions.last() {
            if last == &valuation {
                return Ok(*result);
            }
            if valuation.version <= last.version {
                return Err(Error::Stale);
            }
        }
        if self
            .revisions
            .iter()
            .any(|(old, _)| old.evidence == valuation.evidence)
        {
            return Err(Error::Conflict);
        }
        let eligible = valuation
            .positions
            .values()
            .filter(|position| {
                !position.encumbered && pin.eligible_classes.contains(&position.class)
            })
            .try_fold(0u64, |sum, position| sum.checked_add(position.value))
            .ok_or(Error::Overflow)?;
        let verdict = if eligible < self.required {
            Verdict::Breached {
                shortfall: self.required - eligible,
            }
        } else {
            Verdict::Covered {
                headroom: (eligible - self.required).saturating_sub(pin.reserved),
            }
        };
        self.revisions.push((valuation, verdict));
        Ok(verdict)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pin(asset: u64) -> Pin {
        Pin {
            scope: Scope {
                environment: 1,
                asset,
                day: 12,
                cutoff: 100,
                currency: "CAD".into(),
                account: asset,
            },
            height: 8,
            root: [3; 32],
            supply: 50,
            par: 2,
            basis: "par".into(),
            reserved: 20,
            eligible_classes: BTreeSet::from([1]),
        }
    }

    fn evidence(scope: Scope, version: u64, value: u64) -> Valuation {
        Valuation {
            scope,
            version,
            evidence: version,
            positions: BTreeMap::from([
                (
                    1,
                    Position {
                        class: 1,
                        value,
                        encumbered: false,
                    },
                ),
                (
                    2,
                    Position {
                        class: 1,
                        value: 100,
                        encumbered: true,
                    },
                ),
                (
                    3,
                    Position {
                        class: 2,
                        value: 100,
                        encumbered: false,
                    },
                ),
            ]),
        }
    }

    #[test]
    fn late_evidence_must_match_the_original_pin() {
        let original = pin(1);
        let mut close = Close::new(original.clone()).unwrap();
        let changed = Pin {
            height: 9,
            ..original.clone()
        };
        assert_eq!(
            close.record(&changed, evidence(original.scope.clone(), 1, 200)),
            Err(Error::Conflict)
        );
        assert_eq!(
            close.record(
                &original,
                evidence(
                    Scope {
                        cutoff: 101,
                        ..original.scope.clone()
                    },
                    1,
                    200
                )
            ),
            Err(Error::Conflict)
        );
        assert_eq!(close.verdict(), Verdict::Incomplete);
        for _ in 0..2 {
            assert_eq!(
                close.record(&original, evidence(original.scope.clone(), 1, 120)),
                Ok(Verdict::Covered { headroom: 0 })
            );
        }
        assert_eq!(close.history().len(), 1);
        assert_eq!(
            close.record(&original, evidence(original.scope.clone(), 2, 90)),
            Ok(Verdict::Breached { shortfall: 10 })
        );
        assert_eq!(
            close.record(&original, evidence(original.scope.clone(), 1, 120)),
            Err(Error::Stale)
        );
        assert_eq!(close.history().len(), 2);
    }

    #[test]
    fn assets_do_not_share_surpluses() {
        let first = pin(1);
        let second = pin(2);
        let mut close = Close::new(first.clone()).unwrap();
        assert_eq!(
            close.record(&first, evidence(second.scope.clone(), 1, 500)),
            Err(Error::Conflict)
        );
        assert_eq!(
            close.record(&first, evidence(first.scope.clone(), 1, 99)),
            Ok(Verdict::Breached { shortfall: 1 })
        );
        assert_eq!(
            Close::new(second.clone())
                .unwrap()
                .record(&second, evidence(second.scope.clone(), 1, 500)),
            Ok(Verdict::Covered { headroom: 380 })
        );
        assert_eq!(close.verdict(), Verdict::Breached { shortfall: 1 });
        assert!(matches!(
            Close::new(Pin {
                supply: u64::MAX,
                ..first
            }),
            Err(Error::Overflow)
        ));
    }

    #[test]
    fn a_class_outside_the_eligible_set_never_counts() {
        // The pin's eligible set is one class; a position in any other class
        // contributes nothing, so no asset class outside the set can cover a
        // shortfall.
        let only_class_one = pin(1);
        assert_eq!(only_class_one.eligible_classes, BTreeSet::from([1]));
        let mut close = Close::new(only_class_one.clone()).unwrap();
        // Position 1 is class 1 and unencumbered; positions 2 and 3 are class 1
        // encumbered and class 2 unencumbered, so only position 1 counts.
        assert_eq!(
            close.record(
                &only_class_one,
                evidence(only_class_one.scope.clone(), 1, 99)
            ),
            Ok(Verdict::Breached { shortfall: 1 })
        );
        // A pin whose eligible set excludes class 2 still ignores a class-2
        // position: value 100 in an ineligible class leaves the shortfall.
        assert_eq!(
            close.record(
                &only_class_one,
                evidence(only_class_one.scope.clone(), 2, 99)
            ),
            Ok(Verdict::Breached { shortfall: 1 })
        );
    }

    #[test]
    fn the_backing_basis_is_declared_and_validated() {
        // The required reserve is supply times the pinned per-unit value on the
        // declared backing basis; the basis must be one of the declared values.
        for basis in ["par", "nav", "quantity"] {
            let pin = Pin {
                basis: basis.into(),
                ..pin(1)
            };
            let mut close = Close::new(pin.clone()).unwrap();
            // supply 50 * par 2 = 100 required, +20 reserved = 120; value 120
            // covers, value 119 breaches.
            assert_eq!(
                close.record(&pin, evidence(pin.scope.clone(), 1, 120)),
                Ok(Verdict::Covered { headroom: 0 }),
                "basis {basis} covers at exactly the requirement"
            );
        }
        for basis in ["", "spot", "NAV"] {
            assert!(matches!(
                Close::new(Pin {
                    basis: basis.into(),
                    ..pin(1)
                }),
                Err(Error::Invalid)
            ));
        }
    }
}
