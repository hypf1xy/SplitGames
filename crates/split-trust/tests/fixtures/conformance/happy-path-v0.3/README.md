# SPDX-FileCopyrightText: 2026 SplitGames Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

Positive Sigstore Bundle v0.3 fixture for `verify_sigstore_bundle`
(`sigstore` feature only).

Source: `sigstore/sigstore-conformance`
(`test/assets/bundle-verify/happy-path-v0.3` and
`test/assets/bundle-verify/a.txt`), Apache-2.0. The bundle was signed
with the GitHub Actions OIDC issuer against the Sigstore public-good
instance (SHA-256 message digest, Rekor v1, SCT embedded in the
certificate). Verification uses the offline embedded
`SIGSTORE_PRODUCTION_TRUSTED_ROOT` from `sigstore-verify 0.18.0` —
no network access, no `tuf`. The signed artifact digest is the
SHA-256 of `a.txt`
(`a0cfc71271d6e278e57cd332ff957c3f7043fdda354c4cbb190a30d56efa01bf`),
matching the `payload_sha256` binding used for `.sgh` archives.

Note: the ECDSA P-384 staging conformance bundles (e.g.
`happy-path-v0.3-ephemeral-ecdsa-p384`) use a SHA-384 message digest
and a TSA timestamp not trusted by the embedded staging root, so they
cannot exercise the SHA-256 `payload_sha256` digest path; caller-supplied
staging trusted roots remain supported via `verify_sigstore_bundle`'s
`trusted_root_json` parameter.
