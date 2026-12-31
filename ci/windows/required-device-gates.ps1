# Shared Windows device gate bodies. Dot-source from the candidate checkout
# root in the workflow's existing PowerShell step so its policy and exit
# handling are preserved. The caller owns step timeouts and GPU requirements.
param(
    [Parameter(Mandatory)]
    [ValidateSet('Bundle', 'Wgsl', 'Highlights', 'Contact', 'Resources')]
    [string]$Gate
)

switch -Exact ($Gate) {
    'Bundle' {
        $receipt = Join-Path $env:RUNNER_TEMP 'bundle-required-device.log'
        cargo +stable-x86_64-pc-windows-msvc test --locked -p reachin-gpu --lib bundle_tests -- --test-threads=1 2>&1 | Tee-Object -FilePath $receipt
        if ($LASTEXITCODE -ne 0) { throw 'Required-device bundle tests failed' }
        $names = @(
          'renderer::bundle_tests::bundle_selection_skips_ineligible_draws',
          'renderer::bundle_tests::coverage::bundle_fragment_coverage_once',
          'renderer::bundle_tests::bundle_gpu',
          'renderer::bundle_tests::bundle_frame',
          'renderer::bundle_tests::bundle_integration',
          'renderer::bundle_tests::bundle_directional_visibility',
          'renderer::bundle_tests::component_attribution_and_phase',
          'renderer::bundle_tests::footprint::footprint_reference',
          'renderer::bundle_tests::footprint::footprint_periodic_large_cells',
          'renderer::bundle_tests::footprint::footprint_layer_mass',
          'renderer::bundle_tests::footprint::footprint_frames',
          'renderer::bundle_tests::layers::layer_ablation',
          'renderer::bundle_tests::layers::layer_linear_and_fallback'
        )
        $summary = '^test result: ok\. ' + $names.Count + ' passed; 0 failed; 0 ignored;'
        if (@(Select-String -LiteralPath $receipt -Pattern $summary).Count -ne 1) { throw "Expected $($names.Count) actual bundle tests" }
        foreach ($name in $names) {
          $pattern = '^test ' + [regex]::Escape($name) + ' \.\.\. ok$'
          if (@(Select-String -LiteralPath $receipt -Pattern $pattern).Count -ne 1) { throw "Missing successful test $name" }
        }
    }
    'Wgsl' {
        $receipt = Join-Path $env:RUNNER_TEMP 'wgsl-binding-parity.log'
        cargo +stable-x86_64-pc-windows-msvc test --locked -p reachin-gpu --test wgsl_binding_parity -- --test-threads=1 2>&1 | Tee-Object -FilePath $receipt
        if ($LASTEXITCODE -ne 0) { throw 'WGSL source contract tests failed' }
        if (@(Select-String -LiteralPath $receipt -Pattern '^test result: ok\. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;').Count -ne 1) { throw 'All four WGSL source contract tests must run' }
    }
    'Highlights' {
        $receipt = Join-Path $env:RUNNER_TEMP 'independent-highlights.log'
        cargo +stable-x86_64-pc-windows-msvc test --locked -p reachin-gpu --lib -- --nocapture --test-threads=1 specular_weight_changes_only_primary_lobes roughness_variation_does_not_reshape_retained_coat_in_beauty 2>&1 | Tee-Object -FilePath $receipt
        if ($LASTEXITCODE -ne 0) { throw 'Independent highlight render checks failed' }
        if (@(Select-String -LiteralPath $receipt -Pattern '^test result: ok\. 2 passed; 0 failed; 0 ignored;').Count -ne 1) { throw 'Both actual highlight tests must run' }
    }
    'Resources' {
        $receipt = Join-Path $env:RUNNER_TEMP 'renderer-resource-qa.log'
        $names = @(
          'renderer::tests::showcase::external_hdri_loads_rotates_and_falls_back_cleanly',
          'renderer::tests::optics::verify_accessories_showcase_render'
        )
        # Both tests run in the already-built same lib target; each explicitly
        # refuses an unavailable adapter under this gate's environment flag.
        cargo +stable-x86_64-pc-windows-msvc test --locked -p reachin-gpu --lib -- --test-threads=1 --show-output @names 2>&1 | Tee-Object -FilePath $receipt
        if ($LASTEXITCODE -ne 0) { throw 'Required-device resource receipts failed' }
        if (@(Select-String -LiteralPath $receipt -Pattern '^test result: ok\. 2 passed; 0 failed; 0 ignored;').Count -ne 1) { throw 'Both actual resource tests must run' }
        foreach ($name in $names) {
            # --show-output keeps each result line intact and reports the
            # actual adapter log after the named successes.
            $pattern = '^test ' + [regex]::Escape($name) + ' \.\.\. ok$'
            if (@(Select-String -LiteralPath $receipt -Pattern $pattern).Count -ne 1) { throw "Missing actual test $name" }
        }
    }
    'Contact' {
        cargo +stable-x86_64-pc-windows-msvc test --locked -p reachin-geometry --lib contact::tests -- --nocapture
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        cargo +stable-x86_64-pc-windows-msvc test --locked -p reachin-gpu --lib contact_debug_and_fallback -- --nocapture
    }
}
