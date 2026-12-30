"""Synthetic consumer positives and negatives; no registry or real Blender execution."""
from dataclasses import replace
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch

import carrier
import consume


class ConsumerTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.p = carrier.PROFILE_530
        self.release = self.root / 'release.json'
        self.consumer = self.root / 'consumer.json'
        self.release_obj = carrier.load_json(Path(carrier.__file__).with_name('release-5.3.0-linux-x64.json'))
        self.consumer_obj = carrier.load_json(Path(carrier.__file__).with_name('carrier.lock.json'))
        self.context = self.root/'carrier'
        self.context.mkdir()
        archive = self.context/self.p.archive
        license_bytes = b'fixture only: upstream license not reproduced'
        with tarfile.open(archive,'w:xz') as tar:
            for name,data in ((self.p.root+'/blender',b'fixture, not Blender'),
                              (self.p.root+'/license/COPYING',license_bytes)):
                item=tarfile.TarInfo(name);item.mode=0o755;item.size=len(data)
                tar.addfile(item,io.BytesIO(data))
        self.p = replace(self.p,archive_size=archive.stat().st_size)
        profile_patch = patch.dict(carrier.PROFILES,{self.p.version:self.p})
        profile_patch.start()
        self.addCleanup(profile_patch.stop)
        self.release_obj['archive_sha256'] = carrier.sha256(archive)
        self.consumer_obj.update(enabled=True,manifest_digest='sha256:'+'a'*64,
                                 archive_sha256=self.release_obj['archive_sha256'])
        self.save_locks()
        self.ref = consume.locked_ref(self.release,self.consumer)
        inventory = [{'path':'license/COPYING','sha256':hashlib.sha256(license_bytes).hexdigest()}]
        carrier.write_json(self.context/'licenses.json',inventory)
        self.version = f'Blender {self.p.version}\n build hash: {self.p.build_commit[:12]}'
        self.receipt = {'schema':1,'version':self.p.version,'archive':self.p.archive,
                        'archive_url':self.p.archive_url,'checksum_url':self.p.checksum_url,
                        'archive_sha256':self.release_obj['archive_sha256'],'archive_bytes':archive.stat().st_size,
                        'checksum_file_sha256':'b'*64,'version_output':self.version,
                        'licenses_sha256':carrier.sha256(self.context/'licenses.json'),
                        'corresponding_source':self.release_obj['corresponding_source'],
                        'source_access':carrier.source_access_message(self.p)}
        self.save_receipt()
        self.labels = self.root/'labels.json'
        self.labels.write_text(json.dumps(consume.expected_labels(self.release_obj)))

    def save_locks(self):
        self.release.write_text(json.dumps(self.release_obj));self.consumer.write_text(json.dumps(self.consumer_obj))

    def save_receipt(self):
        (self.context/'receipt.json').write_text(json.dumps(self.receipt))

    def install(self,ref=None,name='install'):
        return consume.verify_and_extract(self.release,self.consumer,self.context,ref or self.ref,
                                          self.labels,self.root/name)

    def test_exact_digest_positive_and_extract(self):
        with patch.object(consume,'blender_version',return_value=self.version) as probe:
            result=self.install()
            probe.assert_called_once_with(result,self.p)
            self.assertTrue((result/'blender').is_file())
            receipt=carrier.load_json(self.root/'install'/'install-receipt.json')
            self.assertEqual(receipt['manifest_ref'],self.ref)
            self.assertEqual(receipt['archive_sha256'],self.release_obj['archive_sha256'])

    def test_disabled_lock_real_cli_fails(self):
        self.consumer_obj.update(enabled=False,manifest_digest=None,archive_sha256=None)
        self.save_locks()
        result=subprocess.run([sys.executable,consume.__file__,'ref','--release',str(self.release),
                               '--consumer',str(self.consumer)],capture_output=True)
        self.assertNotEqual(result.returncode,0)
        self.assertIn(b'not enabled',result.stderr)

    def test_wrong_manifest_reference_fails_before_execution(self):
        with patch.object(consume,'blender_version') as probe:
            with self.assertRaises(ValueError):self.install(self.ref[:-1]+'b')
            probe.assert_not_called()
            self.assertFalse((self.root/'install').exists())

    def test_malformed_or_mismatched_lock(self):
        for value in ('latest','sha256:'+'g'*64,None):
            self.consumer_obj['manifest_digest']=value;self.save_locks()
            with self.assertRaises(ValueError):consume.locked_ref(self.release,self.consumer)
        self.consumer_obj.update(manifest_digest='sha256:'+'a'*64,archive_sha256='c'*64);self.save_locks()
        with self.assertRaises(ValueError):consume.locked_ref(self.release,self.consumer)

    def test_wrong_archive_or_source_metadata_fails_before_execute(self):
        for key,value in (('archive_sha256','d'*64),('version','4.3.2'),('corresponding_source',None),('source_access','missing')):
            original=self.receipt[key];self.receipt[key]=value;self.save_receipt()
            with self.subTest(key=key),patch.object(consume,'blender_version') as probe:
                with self.assertRaises(ValueError):self.install()
                probe.assert_not_called()
            self.receipt[key]=original;self.save_receipt()
        (self.context/self.p.archive).write_bytes(b'tampered archive')
        with patch.object(consume,'blender_version') as probe:
            with self.assertRaises(ValueError):self.install()
            probe.assert_not_called()

    def test_bad_labels_and_license_inventory(self):
        labels=carrier.load_json(self.labels);label='io.reachinstockings.blender.source.complete.sha256';original=labels[label]
        labels[label]='f'*64;self.labels.write_text(json.dumps(labels))
        with patch.object(consume,'blender_version') as probe:
            with self.assertRaises(ValueError):self.install()
            probe.assert_not_called()
        labels[label]=original;self.labels.write_text(json.dumps(labels))
        (self.context/'licenses.json').write_text('[]');self.receipt['licenses_sha256']=carrier.sha256(self.context/'licenses.json');self.save_receipt()
        with patch.object(consume,'blender_version') as probe:
            with self.assertRaises(ValueError):self.install()
            probe.assert_not_called()

    def test_forged_nonempty_license_manifest_rejected_against_extracted_archive(self):
        (self.context/'licenses.json').write_text(json.dumps([{'path':'license/COPYING','sha256':'e'*64}]))
        self.receipt['licenses_sha256']=carrier.sha256(self.context/'licenses.json');self.save_receipt()
        with patch.object(consume,'blender_version') as probe:
            with self.assertRaises(ValueError):self.install()
            probe.assert_not_called()
        self.assertFalse((self.root/'install'/'install-receipt.json').exists())

    def test_wrong_actual_build_refuses_install_receipt(self):
        with patch.object(consume,'blender_version',return_value='Blender 5.3.0\n wrong build'):
            with self.assertRaises(ValueError):self.install()
        self.assertFalse((self.root/'install'/'install-receipt.json').exists())

    def test_pull_helper_cleans_run_local_credentials_on_success_and_failure(self):
        # Synthetic shell fixture; no Docker daemon, registry, or actual token.
        tools = self.root/'fake-bin'; tools.mkdir()
        command = tools/'docker'
        command.write_text(r'''#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "$1" >> "$CALLS"
case "$1" in
  login) test -n "$DOCKER_CONFIG"; cat >/dev/null; printf 'synthetic' > "$DOCKER_CONFIG/config.json" ;;
  pull) test -z "${GHCR_TOKEN-}"; if [[ "$FAIL_PULL" == yes ]]; then exit 17; fi ;;
  logout) test -n "$DOCKER_CONFIG" ;;
  image) test -z "${DOCKER_CONFIG-}"; if [[ "$*" == *RepoDigests* ]]; then printf '%s\n' "$REF"; else printf '{}\n'; fi ;;
  create) test -z "${DOCKER_CONFIG-}"; printf 'never-started-container\n' ;;
  cp) test -z "${DOCKER_CONFIG-}" ;;
  rm) : ;;
  *) exit 99 ;;
esac
''')
        command.chmod(0o755)
        script=Path(consume.__file__).with_name('pull-carrier.sh')
        for fail in ('yes','no'):
            runner=self.root/('runner-'+fail);runner.mkdir()
            log=self.root/('calls-'+fail)
            env={**os.environ,'PATH':str(tools)+os.pathsep+os.environ['PATH'],
                 'RUNNER_TEMP':str(runner),'GITHUB_ACTOR':'fixture','GHCR_TOKEN':'synthetic-token',
                 'CALLS':str(log),'FAIL_PULL':fail,'REF':self.ref}
            result=subprocess.run(['bash',str(script),self.ref,str(runner/'readback')],env=env,capture_output=True)
            self.assertEqual(result.returncode,17 if fail=='yes' else 0)
            self.assertFalse(list(runner.glob('blender-ghcr-auth.*')))
            self.assertNotIn(b'synthetic-token',result.stdout+result.stderr)
            calls=log.read_text().splitlines()
            self.assertEqual(calls[:3],['login','pull','logout'])
            if fail=='yes':self.assertEqual(calls,['login','pull','logout'])
            else:self.assertEqual(calls,['login','pull','logout','image','image','create','cp','rm'])


    def test_event_preselects_only_same_repo_ghcr_or_external_fork_official(self):
        repo='Yscgreedy/ReachinStockings'
        self.assertEqual(consume.installation_route('pull_request',repo,repo,'refs/pull/1/merge'),'ghcr')
        self.assertEqual(consume.installation_route('pull_request','external/ReachinStockings',repo,'refs/pull/1/merge'),'official-fork')
        self.assertEqual(consume.installation_route('push','',repo,'refs/heads/main'),'ghcr')
        self.assertEqual(consume.installation_route('merge_group','',repo,'refs/heads/gh-readonly-queue/main/pr-1-abc'),'ghcr')
        for event,head,base,ref in (('pull_request','',repo,'refs/pull/1/merge'),('push','',repo,'refs/heads/feature'),('merge_group','',repo,'refs/heads/gh-readonly-queue/dev/pr-1-abc'),('workflow_dispatch','',repo,'refs/heads/main'),('pull_request',repo,'','refs/pull/1/merge')):
            with self.assertRaises(ValueError):consume.installation_route(event,head,base,ref)

    def test_selected_route_requires_one_matching_success(self):
        ghcr=self.root/'ghcr-install';official=self.root/'official-install'
        for root in (ghcr,official):
            root.mkdir(); executable=root/'blender';executable.write_text('fixture');executable.chmod(0o755)
        self.assertEqual(consume.selected_root('ghcr',str(ghcr),''),ghcr)
        self.assertEqual(consume.selected_root('official-fork','',str(official)),official)
        for route,g,o in (('ghcr','',str(official)),('official-fork',str(ghcr),''),('ghcr',str(ghcr),str(official)),('official-fork','',''),('unknown',str(ghcr),''),('ghcr','relative','')):
            with self.assertRaises(ValueError):consume.selected_root(route,g,o)

    def test_official_fork_installer_requires_reviewed_pin_before_prepare(self):
        def fake_prepare(release,consumer,destination):
            root=destination/'extracted'/self.p.root;root.mkdir(parents=True)
            executable=root/'blender';executable.write_text('fixture');executable.chmod(0o755)
            print('synthetic receipt')
        out=self.root/'fork'
        with patch.object(consume,'prepare',side_effect=fake_prepare) as prepare:
            root=consume.official_install(self.release,self.consumer,out)
            prepare.assert_called_once_with(self.release,self.consumer,out)
            self.assertEqual(root,out/'extracted'/self.p.root)
        self.consumer_obj['archive_sha256']='c'*64;self.save_locks()
        with patch.object(consume,'prepare') as prepare:
            with self.assertRaises(ValueError):consume.official_install(self.release,self.consumer,self.root/'bad-fork')
            prepare.assert_not_called()
            self.assertFalse((self.root/'bad-fork').exists())

    def _assert_carrier_steps(self, body, step_prefix, route_token):
        steps=body.split(step_prefix)
        route=next(s for s in steps if s.startswith('Preselect Blender installation route'))
        resolve=next(s for s in steps if s.startswith('Validate immutable Blender carrier lock'))
        pull=next(s for s in steps if s.startswith('Pull exact private GHCR carrier'))
        verify=next(s for s in steps if s.startswith('Verify carrier archive, provenance'))
        official=next(s for s in steps if s.startswith('Install pinned official Blender 5.3 for preselected external fork PR'))
        gate=next(s for s in steps if s.startswith('Require exactly the preselected verified Blender installation'))
        self.assertIn('consume.py route',route);self.assertIn(route_token,route)
        self.assertLess(steps.index(route),steps.index(pull))
        self.assertLess(steps.index(pull),steps.index(gate))
        for step in (resolve,pull,verify):self.assertIn("if: steps.blender-route.outputs.route == 'ghcr'",step)
        self.assertIn("if: steps.blender-route.outputs.route == 'official-fork'",official)
        self.assertIn('consume.py official-install',official)
        self.assertIn('GHCR_TOKEN:',pull)
        for step in (route,resolve,verify,official,gate):self.assertNotIn('GHCR_TOKEN',step)
        self.assertNotIn('failure()',official);self.assertNotIn('always()',official)
        self.assertNotIn('continue-on-error',body)
        self.assertIn('consume.py selected-root',gate)
        self.assertIn('steps.ghcr-install.outputs.installed',gate)
        self.assertIn('steps.official-install.outputs.installed',gate)

    def test_workflow_routes_are_mutually_exclusive_and_never_fallback(self):
        repo=Path(consume.__file__).resolve().parents[2]
        action_body=(repo/'.github/actions/install-blender-carrier/action.yml').read_text(encoding='utf-8')
        self._assert_carrier_steps(action_body,'    - name: ','inputs.head_repo')
        native_body=(repo/'.github/workflows/blender-native.yml').read_text(encoding='utf-8')
        self.assertNotIn('continue-on-error',native_body)
        self.assertIn('uses: ./.github/actions/install-blender-carrier',native_body)
        self.assertEqual(native_body.count('head_repo: ${{ github.event.pull_request.head.repo.full_name }}'),4)
        self.assertEqual(native_body.count('uses: ./.github/actions/install-blender-carrier'),4)
        expected_token_expr = "ghcr_token: ${{ (github.event_name != 'pull_request' || github.event.pull_request.head.repo.full_name == github.repository) && secrets.GITHUB_TOKEN || '' }}"
        self.assertEqual(native_body.count(expected_token_expr),4)
        wrinkle_body=(repo/'.github/workflows/wrinkle-handoff.yml').read_text(encoding='utf-8')
        self._assert_carrier_steps(wrinkle_body,'      - name: ','github.event.pull_request.head.repo.full_name')

    def test_blender_native_ghcr_token_expression_trust_cases(self):
        repo=Path(consume.__file__).resolve().parents[2]
        native_body=(repo/'.github/workflows/blender-native.yml').read_text(encoding='utf-8')
        token_expr = "(github.event_name != 'pull_request' || github.event.pull_request.head.repo.full_name == github.repository) && secrets.GITHUB_TOKEN || ''"
        self.assertEqual(native_body.count(f"ghcr_token: ${{{{ {token_expr} }}}}"),4)

        def eval_expr(event_name, head_repo, repository, token='tok-secret'):
            trusted = (event_name != 'pull_request') or (head_repo == repository)
            return (trusted and token) or ''

        base_repo = 'Yscgreedy/ReachinStockings'
        self.assertEqual(eval_expr('pull_request', 'external/ReachinStockings', base_repo), '')
        self.assertEqual(eval_expr('pull_request', base_repo, base_repo), 'tok-secret')
        self.assertEqual(eval_expr('merge_group', '', base_repo), 'tok-secret')


if __name__=='__main__':unittest.main()
