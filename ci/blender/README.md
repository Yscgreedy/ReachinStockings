# Blender checked carrier bootstrap

This is a checked **archive carrier**, not a runtime environment. `FROM scratch`
contains the selected, reviewed official Linux x64 archive, its receipt and bundled-license inventory.
There is no Rust/project binary, shell, base distribution or container execution.
The normal Native Blender and knee acceptance workflows are unchanged. Their
future digest-pinned consumers must extract and execute Blender on the same host,
and still run every original acceptance test.

A path-filtered pull request verifies the official HTTPS checksum row, actual
archive hash, version/build hash and stopped-container readback with read-only
permissions. It also downloads and scans the two official source archives, without
extracting all dependency packages. This is a one-time setup/refresh check, not a
new gate on every routine PR. The official source MD5 receipts are recorded along
with independently computed SHA-256, exact build files and package inventory.
No actual archive or source hash is prefilled in this bootstrap.

Only explicitly reviewed `ReleaseProfile` records can be selected by a release lock. The selected Blender 5.3.0 profile has publication disabled. A future release needs its own upstream archive, build commit, source archive identities and hashes. Only a reviewed later
change to pin the exact binary SHA and fresh verified source receipt, confirm
corresponding-source availability and explicitly enable publication can reach the
trusted-main read-only verifier. Only after its fresh source-approved verification, a one-day same-run artifact of the exact archive and provenance is uploaded. Since this repository is public, the artifact is treated as a binary distribution and is also gated on corresponding-source access. A separate package-write job requires the verified readiness output and artifact ID; it validates that artifact against the same commit, run, attempt, archive/source locks and license inventory before building the scratch carrier, without executing Blender. If only the publication job is retried in a later run attempt, it fails rather than reuse an older attempt artifact: rerun the complete verification. No fork PR or PR verification can publish; no PAT, registry
secret, package visibility change or direct-main write is needed. A successful
publish must report and read back the registry manifest digest; only then may a
separate consumer PR set `carrier.lock.json` to its exact digest and archive hash.
A missing/incorrect digest or archive must fail rather than silently substitute a tag. Consumer-lock-only changes do not trigger a fresh source archive download or another publication; a reviewed release-lock change on main (or explicit main dispatch) is the publication trigger.

Blender 5.3.0 supplies the same-version plain source and complete dependency
source archive. The official source links are:

- https://download.blender.org/source/blender-5.3.0.tar.xz
- https://download.blender.org/source/blender-with-libraries-5.3.0.tar.xz

The upstream complete archive scheme is described in Blender's
[complete archive policy](https://projects.blender.org/blender/blender/issues/99488).
The verification job checks these archives and samples from their actual package
inventory. It does not infer all license obligations from a few sample hashes.
Before redistribution, review the complete corresponding-source and bundled-license
inventory, validate that the above links and instructions provide equivalent no-cost
source access to recipients, and take responsibility for continued availability while
distributing the binary (GPLv3 §6(d)). If any source or license evidence is missing,
leave publication disabled. The archive retains its upstream license notices. No
source archive is added to each binary carrier pull.
