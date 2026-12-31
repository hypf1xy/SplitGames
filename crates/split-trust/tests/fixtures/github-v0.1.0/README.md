# SPDX-FileCopyrightText: 2026 SplitGames Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

Real GitHub Actions OIDC-signed Sigstore Bundle v0.3 fixture for
`verify_registry_entry` (`sigstore` feature only).

Source: `hypf1xy/SplitGames-Handlers` tag `v0.1.0`
(`.github/workflows/sign.yml`, run 52941853775). The bundle signs the
canonical payload byte string of `handlers/sample-game/` (mirror of
`split-trust::payload_canonical_bytes`); its SHA-256 message digest is
`payload_sha256` (`26bc7b2236b25cbf43ea10f8465c5a794491ae646500aa006353cc0ad2194862`).
Verification uses the offline embedded `SIGSTORE_PRODUCTION_TRUSTED_ROOT`
— no network access. `trust-policy.json` is the published policy from
that repository.
