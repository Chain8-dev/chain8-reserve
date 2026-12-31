<!--
SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
SPDX-FileCopyrightText: Copyright Contributors to the Chain8:Reserve
SPDX-License-Identifier: Apache-2.0
-->

# Chain8:Reserve - README

[![License: Apache 2.0](https://img.shields.io/badge/License-Apache_2.0-blue.svg)](LICENSE)

The daily per-asset reserve assessment: pinned exposure, custodian valuations
and breach or headroom calculation.

## 1. Summary

Chain8:Reserve assesses one asset at one calendar close. It separates
coverage of circulating supply from capacity remaining after unpaid
redemptions. A late statement is compared with the original pinned exposure,
never with today's balance.

## 2. Motivation

A reserve test must use supply at the day-close block height and the reserve
market value at the same instant. Otherwise a later issuance, redemption or
balance movement changes the meaning of an earlier close. Missing evidence
must block issuance, and a correction must leave earlier assessments
inspectable; a single mutable balance would hide the basis of earlier
decisions.

## 3. Architecture & High-Level Design

```mermaid
graph TD
    subgraph platform["Sentin8 platform"]
        AUTH["Sentin8:Auth"]
        SHIELD["Shield"]
        BUS["Sentin8:Bus"]
        CRON["Sentin8:Cron<br/>daily close"]
        SYS["Sentin8:Sys"]
        STAT["Sentin8:Stat"]
        CAPT["Sentin8:Captain"]
    end
    subgraph chain8["Chain8 vertical"]
        RES["Chain8:Reserve"]
        NODE["Chain8:Node<br/>pinned supply and close"]
        ISSUER["Chain8:Issuer<br/>issuance eligibility"]
        REG["Chain8:Regulatory<br/>close evidence"]
    end
    subgraph external["Trust boundary"]
        CUST["Qualified custodian<br/>positions and attestation"]
        SECRETS["Sentin8:Secrets<br/>evidence credential reference"]
    end
    PG[("chain8 database<br/>schema reserve")]
    OPERATOR["Reserve operator"] -->|"BFF /proxy/chain8/*"| RES
    RES -->|"verify token or workload cert"| AUTH
    RES -->|"step-5 policy"| SHIELD
    RES <-->|"FORCE RLS / reserve schema"| PG
    RES -->|"outbox / POST /v1/produce"| BUS
    RES -->|"POST /v1/audit"| SYS
    RES -->|"telemetry"| STAT
    CAPT -->|"GET /v1/health, scale, drain"| RES
    CRON -->|"M2M / internal par-check schedule"| RES
    RES -->|"GET supply at pinned height"| NODE
    RES -->|"M2M attestation, credential by reference"| CUST
    CUST -->|"position evidence"| RES
    RES -->|"credential reference"| SECRETS
    RES -->|"backing permission and breach"| ISSUER
    RES -->|"close evidence"| REG
```

The service runs as the `chain8-reserve` binary on the Sentin8 shell. It
exposes health, par-check, valuation and attestation routes over the `reserve`
schema, with the close and valuation core behind them. [DESIGN.md](DESIGN.md)
documents the schema, routes, registration and recovery behavior.

## 4. Key Traits and Data Structures

- `Scope` - environment, asset, calendar day, cutoff, currency and custody
  account. It binds a close to one asset and one accounting instant.
- `Pin` - finalized block height, state root, supply, par value, reserved
  claims and the eligible reserve classes derived from `reserve.classes` at pin
  time. It is immutable for the close.
- `Position` - reserve class (one of the asset's registered classes), market
  value and encumbered flag for one custody holding.
- `reserve.classes` rows - the asset's named reserve classes: class id, code,
  label and eligibility, applied from the deployment profile.
- `Valuation` - version, evidence identity and positions for the pinned scope.
- `Verdict` - incomplete, breached with shortfall, or covered with headroom.
- `Close` - the original pin and ordered `(Valuation, Verdict)` revisions.
- `service-registration.json` and `--print-registration` - enrollment metadata
  for scopes, roles, SQL, schedules, M2M grants, policy sets and admin UI.

## 5. Rationale, Trade-offs, and Alternatives

- **Immutable pin over recomputing supply.** Recomputing today's supply would
  make a late reserve statement compare different instants. The cost is an
  explicit pin and evidence lookup; the benefit is a reproducible close.
- **Versioned revisions over overwriting a balance.** Corrections remain
  explainable and earlier decisions stay inspectable. The cost is memory and
  linear evidence checks.
- **Separate eligibility and encumbrance over accepting any reserve asset.**
  Only unencumbered positions in the asset's eligible class set count. The
  stricter rule avoids counting a pledged or ineligible holding.
- **No cross-asset netting over a pooled reserve view.** A surplus for one
  asset cannot cover another's shortfall. Each asset carries its own
  reserve account and assessment.
- **Rejected:** treating missing evidence as zero or covered, using the next
  close as a substitute height, accepting a statement for another cutoff,
  counting encumbered value, and netting one asset's surplus against another.

## 6. Internal Implementation & Invariants

- Scope identifiers, day, cutoff, height, par and root must be nonzero;
  currency is uppercase and the eligible class set is non-empty.
- The required backing (supply times the pinned per-unit value on the asset's
  declared backing basis) and that plus reserved claims must fit the amount
  type. A valuation with no positions is a valid zero-eligible valuation, not
  an automatic pass.
- Identical latest evidence returns the prior verdict without appending. A
  lower or equal version is stale, and reuse of an evidence identity under a
  different valuation is a conflict.
- Shortfall equals the required backing minus eligible value when below it.
  Headroom equals excess over the required backing minus reserved claims,
  floored at zero.
- `history` is read-only; a correction never rewrites the pin or an earlier
  revision.
- No unsafe blocks are present.

Build and test through the group wrappers: `make build`, `make test`,
`make test-reserve`. The tests prove the decision rules against controlled
pins and valuations; they do not prove a live custodian response or host
crash recovery.

## 7. Unresolved Questions / Future Designs

- Which authenticated custodian interface supplies positions and attestations,
  and how is one position's exclusive allocation attested across assets?
- How are the pin, revisions and evidence retained and recovered across a
  process or database failure?
- Which service entry point and registration printer expose this core as the
  enrolled `chain8-reserve` binary?
- What evidence age or staleness bound must a close enforce beyond its
  explicit cutoff?