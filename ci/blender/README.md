# Blender checked carrier bootstrap

This is a checked **archive carrier**, not a runtime environment. `FROM scratch`
contains the selected, reviewed official Linux x64 archive, its receipt and bundled-license inventory.
There is no Rust/project binary, shell, base distribution or container execution.
The carrier producer and consumer leave the Native Blender and knee acceptance
gates intact. Both same-repository workflows now require the exact digest-pinned
Blender 5.3 archive carrier, verify its source/receipt/license data, safely extract
and execute Blender on the runner, and run every original acceptance test.

A path-filtered pull request verifies the official HTTPS checksum row, actual
archive hash, version/build hash and stopped-container readback with read-only
permissions. It also downloads and scans the two official source archives, without
extracting all dependency packages. This is a one-time setup/refresh check, not a
new gate on every routine PR. The official source MD5 receipts are recorded along
with independently computed SHA-256, exact build files and package inventory.
The release lock is populated only from the actual verification-only receipts below.

Only explicitly reviewed `ReleaseProfile` records can be selected by a release lock. The selected Blender 5.3.0 profile is pinned to the observed official archive and source receipts. A future release needs its own upstream archive, build commit, source archive identities and hashes. Only a reviewed release lock with the exact binary SHA and verified source receipt,
corresponding-source availability commitments and publication enabled can reach the
trusted-main read-only verifier. Only after its fresh source-approved verification, a one-day same-run artifact of the exact archive and provenance is uploaded. Since this repository is public, the artifact is treated as a binary distribution and is also gated on corresponding-source access. A separate package-write job requires the verified readiness output and artifact ID; it validates that artifact against the same commit, run, attempt, archive/source locks and license inventory before building the scratch carrier, without executing Blender. If only the publication job is retried in a later run attempt, it fails rather than reuse an older attempt artifact: rerun the complete verification. No fork PR or PR verification can publish; no PAT, registry
secret, package visibility change or direct-main write is needed. A successful
publish must report and read back the registry manifest digest. The
[trusted publication run](https://github.com/Yscgreedy/ReachinStockings/actions/runs/51976430955/job/160703688391)
successfully pushed and pulled the exact registry manifest
`ghcr.io/yscgreedy/reachinstockings-blender-carrier@sha256:52303134c7928c0d7461762755df8a9db5e94a73b4873b33b9e006cafcbe80b5`
and read identical official archive bytes from a stopped container. The
consumer lock pins that observed digest and the verified archive hash.
A missing/incorrect digest or archive must fail rather than silently substitute a tag. Consumer-lock-only changes do not trigger a fresh source archive download or another publication; a reviewed release-lock or producer-workflow change on main (or explicit main dispatch) is the publication trigger. A producer workflow repair must re-run trusted verification from scratch rather than reuse an earlier attempt artifact.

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

## Verified source access and continued availability

The [verification-only run](https://github.com/Yscgreedy/ReachinStockings/actions/runs/51969998919/job/160682478533)
checked the official 406,944,100-byte binary archive (SHA-256
`dacb8264197a3f7fda6001285a5a506fc97ee943881261c2c3bd63c882f22e05`,
Blender 5.3.0 build `02f0899d78e3`) and read the identical archive back from
an unstarted scratch container. It also verified the actual source archives:

| Source (links above) | Bytes | Official MD5 | Computed SHA-256 |
| --- | ---: | --- | --- |
| Plain 5.3.0 | 96142896 | `981f210e8d38a89df03a9def9cbc8ddf` | `a8faedaef3e8bcf1465ec3f672733b94854ff75b8c1755dcf43424af8bcacab2` |
| Complete 5.3.0 with libraries | 2454963464 | `e25932e8f00a8255d33000b8f3499679` | `7998a6a572c033af80fedd40697d44afa345c92807e52381a47bcf6ed8a48d53` |

The pinned receipt lists 123 files in the complete dependency-package inventory,
three independently checked package samples, source build files and upstream
license paths. It records actual engineering evidence, not a comprehensive legal
certification of every dependency/license. Every trusted publication must repeat
the full download/hash/source validation against this lock before uploading any
binary artifact or creating the package-write job. The one-day transfer artifact
retention is not source retention: the source archives remain independently
accessible through the official upstream no-cost links, and neither source archive
is repackaged into GHCR.

For as long as this binary carrier is offered, maintain equivalent corresponding
source access. The trusted-main, read-only weekly `Blender corresponding-source availability`
workflow checks both exact official source URLs with HEAD and both small checksum manifests
for expected content lengths and exact MD5 rows, logs dated receipts, and downloads no
source archive or registry image. This checks availability and official identity metadata,
not full archive-byte hashes. The pinned receipt and dated results must be retained. Pausing new publication does not stop this monitor: retain the corresponding-source lock and availability checks while any previously offered carrier bytes remain available. Only a never-published bootstrap without a source commitment skips monitoring. On any mismatch or loss of access, stop
new publication and consumer promotion, notify the maintainer, and arrange verified corresponding source
availability before continuing distribution. Retaining only a checksum or a dead
link is not sufficient. If upstream availability cannot be maintained, the
maintainer must arrange equivalent no-cost access to the exact complete source or
stop offering the binary. Keep the source instructions and upstream licenses
accessible to every recipient, including recipients of the short-lived transfer
artifact. This does not change package visibility or assert that future upstream
availability has already been verified.

## Consuming the verified private carrier

The Native and knee jobs request only repository content read and package read.
They validate the lock, pull the exact manifest (never a tag), confine registry
credentials to a freshly allocated Docker config, log out and remove that config
before copying from a stopped container, and independently verify provenance,
archive SHA/size, actual license inventory and Blender version/build. Only then
add the extracted Blender directory to the runner PATH. Failure is a failed check,
not a silent official-download fallback or skipped test.

External fork pull requests preserve the existing full acceptance workflow by
preselecting the same official Blender 5.3 source before registry access. The
release-lock archive SHA/size, strict checksum row, safe extraction and actual
version/build checks still apply, followed by identical native tests. No GHCR
login or package token is injected in the fork installation steps. Main and
same-repository pull requests always select GHCR; an auth/hash/registry failure
never switches route. Exactly one successful installation output matching the
preselected event is required before exposing Blender on PATH. This change does
not alter GHCR package visibility.
