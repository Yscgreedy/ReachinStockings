# Main CI shadow: reviewed live profile and activation boundaries

Status: report-only. This changes the observer's evidence interpretation, not any
required check, workflow job condition, runner, cache write, or PR acceptance.
Reference: #397.

## Reviewed policy refresh

The old fixed policy was verified against main `43dff79d`. On
`ed1ba30e9bcbcf7eca3ebcbfd030e900e4061727` (#469), the natural observer
[53236292538](https://github.com/Yscgreedy/ReachinStockings/actions/runs/53236292538)
reported five changed entries, no added/removed entries and no truncation.
The following source changes were inspected independently rather than assuming
that a new SHA represents an equivalent workflow.

| Input | Reviewed changes |
| --- | --- |
| `blender-native.yml` | Mixed OBJ build/shard validation; placed SVG cold/reopen checks; exact optional full-leg capture/retention pair. Other Blender shard jobs remain mandatory if selected; no candidate reuse for the artifact chain. |
| `cpu-asset-checks.yml` | Three additional Python QA module minimums and renderer resource CPU receipt. No removed jobs or tests in this delta. |
| `windows-checks.yml` | Extended named Rust and mounted TSX receipts; real Windows package validation and main-only package cache; wear producer precedes mounted TSX consumer and publishes only when Studio UI is selected; real device resource and optical diagnostics. The build entry changed to the standalone Studio lib, following the TSX retirement. |
| `ci_change_classifier.py` and its tests | Windows launcher and package script routing includes wear producer; regression checks enforce predecessor for mounted UI. Other routes still preserve the prior fallback. |

The remaining eleven workflows and shared action tree were unchanged in the live
observer's policy comparison. The carrier publication PR path list includes the
actual ordered negative `!ci/blender/carrier.lock.json` entry. Changes anywhere
under `ci/` remain an earlier conservative full-run decision. The supported
pattern subset rejects unrecognized syntax instead of silently ignoring it.

The historical `workflow_dispatch` replay of #411 retains the exact old policy;
it does not acquire the new profile. Its fixed paths do not include the
launcher/package routes that changed in the classifier. No historical checkout or
artifact execution is added.

The live profile requires the new named work receipts and exact conditional step
pairs. In particular, a missing or duplicated conditional receipt is a failure,
an owned PR cannot silently choose the external-fork Blender carrier, the package
cache publications are main-only, and wear upload success must match the UI route.
Current natural evidence for step shape (not a new authenticated observer run):
#469's 27 actual jobs, #458's CLI-only wear upload skip, #459's full-leg capture
and retention success. Unit fixtures test both positive and refusal cases.

## What a positive report does **not** establish

- A GitHub Actions PR cache (including Python pip) is not proof that the exact
  cache key/version/scope exists on main. The report labels every candidate as
  requiring trusted main-publication assessment.
- Native QuickJS currently consumes an artifact from the wear producer in the
  same workflow run and attempt. Main must run the producer if the consumer
  still runs; proving only one PR job is not sufficient to skip either side.
  Even proving both does not establish cache readiness.
- A verified test-tree receipt is not permission to skip, nor proof of an
  independent bypass-actor list if GitHub's read-only API hides it.
- The observer workflow itself is excluded from its workflow-fingerprint set
  because it is diagnostic only. Before any enforcement, review/pin the actual
  gating workflow, resolver and its dependencies too; never accept a
  self-authorizing output or a PR-provided report/artifact.

## Next reviewed activation tranche

1. After any subsequent Windows workflow policy change, independently inspect
   the exact final blob and receipt semantics before refreshing its pin. Do not
   auto-accept workflow changes, hashes or job lists. Keep the old profile
   disabled on mismatch.
2. Collect natural main-positive observations with signed, exact parent/tree
   receipts and compare corresponding actual main durations and cache
   restore/publish responsibilities. A job-seconds proxy is not savings.
3. Implement a separate default-off main-only decision path with read-only
   authenticated evidence, exact same current source/head/tree, strict rejected
   input fallback, protected-branch policy, and no changes to PR full affected
   gates. For main cache obligations, either retain the job or prove its exact
   main-scoped cache on the actual target runner; a cache miss or uncertainty
   must execute the current job. Do not transfer PR executables/artifacts into
   main. Keep same-attempt wear/UI jobs together unless producer duties are
   explicitly retained.
4. Preserve smoke/three aggregate checks, device/Blender/specialty gates and
   published cache duties. Retain full-run for release, scheduling, manual,
   changes to CI/toolchains, stale or missing evidence, unknown owner/bypass
   authority, and failure/timeout. Require separate approval of real reuse and
   evidence for unchanged merge-before-main coverage.

This tranche provides no gate outputs, conditional skipping or savings claim.

### Windows named-core candidate compatibility (#479)

The live Windows workflow pin alone is updated to the independently reviewed
late-binding candidate workflow. The original seven-crate work witness must
succeed; both alternate candidate steps must be explicitly skipped, and the
exclusive route assertion and original ABI/path witnesses must succeed. The
Windows classifier must execute the new synthetic candidate controls. A
successful opt-in candidate, including its internal fallback to the full suite,
is deliberately not interchangeable with an actual legacy full-step receipt:
Shadow keeps full work. The fixed historical #411 policy and step predicates,
other live fingerprints and report-only behavior are unchanged. No actual
activation or repository variable change is authorized by this compatibility.
