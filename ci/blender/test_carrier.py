import io
from dataclasses import replace
import json
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch

import carrier as c

P = c.PROFILE_530


class CarrierTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.addCleanup(self.tmp.cleanup)
        self.release = self.root / 'release.json'
        self.lock = c.load_json(Path(c.__file__).with_name('release-5.3.0-linux-x64.json'))
        # Synthetic disabled-path controls do not depend on the live publication lock.
        self.lock.update(archive_sha256=None, publication_enabled=False, corresponding_source=None)
        self.save_lock()

    def save_lock(self):
        self.release.write_text(json.dumps(self.lock), encoding='utf-8')

    def test_strict_official_sha_row(self):
        good = f"{'a'*64} *{P.archive}\n".encode()
        self.assertEqual(c.official_checksum(good, P), 'a'*64)
        for bad in (b'', good + good, good.replace(b'*', b'../'),
                    good.replace(b'a'*64, b'G'*64), good.rstrip() + b' extra\n'):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                c.official_checksum(bad, P)

    def test_source_checksum(self):
        name = 'blender-5.3.0.tar.xz'
        good = f"{'a'*32}  {name}\n".encode()
        self.assertEqual(c.source_checksum(good, name), 'a'*32)
        for bad in (good + good, good.replace(b'  ', b' '), good.replace(b'a'*32, b'z'*32)):
            with self.assertRaises(ValueError):
                c.source_checksum(bad, name)

    def test_release_identity_and_duplicate_keys(self):
        self.assertIsNone(c.release_lock(self.release)['archive_sha256'])
        self.lock['archive_url'] = 'https://example.com/' + P.archive
        self.save_lock()
        with self.assertRaises(ValueError):
            c.release_lock(self.release)
        self.release.write_text('{"schema": 1, "schema": 1}')
        with self.assertRaises(ValueError):
            c.load_json(self.release)

    def test_digest_and_consumer(self):
        p = self.root / 'consumer.json'
        obj = c.load_json(Path(c.__file__).with_name('carrier.lock.json'))
        # Test a synthetic disabled consumer independently of the published live lock.
        obj.update(enabled=False, manifest_digest=None, archive_sha256=None)
        p.write_text(json.dumps(obj))
        self.assertFalse(c.consumer_lock(p)['enabled'])
        obj['enabled'] = True
        for ref in (None, 'latest', 'sha256:' + 'g'*64, 'sha256:' + 'a'*63):
            obj.update(manifest_digest=ref, archive_sha256='b'*64)
            p.write_text(json.dumps(obj))
            with self.assertRaises(ValueError):
                c.consumer_lock(p)
        obj['manifest_digest'] = 'sha256:' + 'a'*64
        p.write_text(json.dumps(obj))
        self.assertTrue(c.consumer_lock(p)['enabled'])
        obj['version'] = '5.3.0-unreviewed'
        p.write_text(json.dumps(obj))
        with self.assertRaises(ValueError):
            c.consumer_lock(p)

    def test_hash_mismatch_and_unapproved_url(self):
        p = self.root / 'archive'
        p.write_bytes(b'test archive')
        c.check_archive(p, c.sha256(p))
        with self.assertRaises(ValueError):
            c.check_archive(p, 'a'*64)
        with self.assertRaises(ValueError):
            c.download('https://example.com/file', self.root / 'bad', 100, P)
        self.assertFalse((self.root / 'bad').exists())
        with self.assertRaises(ValueError):
            c.NoRedirect().redirect_request(None, None, 302, 'redirect', {}, P.archive_url)

    def tar(self, members, filename='fixture.tar.xz'):
        p = self.root / filename
        with tarfile.open(p, 'w:xz') as tar:
            for name, data, kind in members:
                m = tarfile.TarInfo(name)
                if kind == 'file':
                    m.mode = 0o755
                    m.size = len(data)
                    tar.addfile(m, io.BytesIO(data))
                elif kind == 'link':
                    m.type = tarfile.SYMTYPE
                    m.linkname = data
                    tar.addfile(m)
                else:
                    m.type = tarfile.DIRTYPE
                    tar.addfile(m)
        return p

    def test_safe_extraction_and_license_inventory(self):
        p = self.tar([(P.root+'/blender', b'fixture not actual Blender', 'file'),
                      (P.root+'/license/GPL.txt', b'fixture license', 'file'),
                      (P.root+'/internal', 'license/GPL.txt', 'link')])
        root = c.extract_archive(p, self.root / 'out', P)
        self.assertEqual(c.licenses(root)[0]['path'], 'license/GPL.txt')
        self.assertEqual((root/'internal').read_bytes(), b'fixture license')

    def test_extraction_negative_paths_and_links(self):
        controls = [('../outside', b'boom', 'file'), ('/absolute', b'boom', 'file'),
                    (P.root+'/../escape', b'boom', 'file'),
                    (P.root+'/link', '../../outside', 'link'),
                    (P.root+'/link', '/outside', 'link'),
                    (P.root+'/blender', b'duplicate', 'file')]
        for i, bad in enumerate(controls):
            p = self.tar([(P.root+'/blender', b'fixture', 'file'), bad], f'bad{i}.tar.xz')
            with self.subTest(bad=bad[0]), self.assertRaises((ValueError, tarfile.TarError)):
                c.extract_archive(p, self.root / f'out{i}', P)
        self.assertFalse((self.root / 'outside').exists())

    def test_expanded_size_and_missing_executable(self):
        p = self.tar([(P.root+'/license.txt', b'license', 'file')])
        with self.assertRaises(ValueError):
            c.extract_archive(p, self.root / 'out1', P)
        with patch.object(c, 'MAX_EXPANDED', 1), self.assertRaises(ValueError):
            c.extract_archive(p, self.root / 'out2', P)

    def readback_fixture(self):
        a, b = self.root/'context', self.root/'readback'
        a.mkdir(); b.mkdir()
        for d in (a, b):
            (d/P.archive).write_bytes(b'fixture archive')
            (d/'licenses.json').write_text('[]\n')
            c.write_json(d/'receipt.json', {'version': P.version, 'archive': P.archive, 'archive_sha256': c.sha256(d/P.archive),
                'archive_bytes': (d/P.archive).stat().st_size,
                'licenses_sha256': c.sha256(d/'licenses.json')})
        return a, b

    def test_readback_actual_cli_and_mutants(self):
        a, b = self.readback_fixture()
        args = [sys.executable, c.__file__, 'readback', '--context', str(a), '--readback', str(b)]
        result = subprocess.run(args, check=True, capture_output=True, text=True)
        self.assertIn(c.sha256(b/P.archive), result.stdout)
        (b/P.archive).write_bytes(b'wrong archive')
        self.assertNotEqual(subprocess.run(args, capture_output=True).returncode, 0)
        (b/P.archive).write_bytes((a/P.archive).read_bytes())
        (b/'licenses.json').write_text('wrong')
        with self.assertRaises(ValueError):
            c.verify_readback(a, b)
        (b/'licenses.json').write_bytes((a/'licenses.json').read_bytes())
        (b/'extra').write_text('bad')
        with self.assertRaises(ValueError):
            c.verify_readback(a, b)

    def test_publication_disabled_and_unpinned_source(self):
        a, _ = self.readback_fixture()
        output = self.root/'output'
        result = subprocess.run([sys.executable, c.__file__, 'publication-ready', '--release', str(self.release),
            '--receipt', str(a/'receipt.json'), '--github-output', str(output)], check=True, capture_output=True)
        self.assertEqual(output.read_text(), 'ready=false\n')
        self.assertIn(b'disabled', result.stdout)
        self.lock['publication_enabled'] = True
        self.save_lock()
        with self.assertRaises(ValueError):
            c.publication_ready(self.release, a/'receipt.json', None)
        self.lock['archive_sha256'] = c.sha256(a/P.archive)
        self.save_lock()
        with self.assertRaises(ValueError):
            c.publication_ready(self.release, a/'receipt.json', None)

    def test_source_tar_scanning_and_wrong_version_blob(self):
        root = 'blender-5.3.0'
        content = b'versions fixture'
        versions = root+'/build_files/build_environment/cmake/versions.cmake'
        members = [(versions, content, 'file'), (root+'/GNUmakefile', b'make', 'file'),
                   (root+'/build_files/utils/make_source_archive.py', b'archive', 'file'),
                   (root+'/COPYING', b'license', 'file')]
        p = self.tar(members)
        with self.assertRaises(ValueError):
            c.source_scan(p, P.sources[0])
        import hashlib
        pin = hashlib.sha1(f'blob {len(content)}\0'.encode()+content).hexdigest()
        spec = replace(P.sources[0], versions_blob=pin)
        result = c.source_scan(p, spec)
        self.assertEqual(result['build_files_git_blob'][versions], pin)
        self.assertEqual(result['license_paths'], [root+'/COPYING'])
        with self.assertRaises(ValueError):
            c.source_scan(p, replace(spec, package_samples=(("fixture","sha256","a"*64),)))


    def test_source_package_stream_hash_and_negative(self):
        import hashlib
        root = 'blender-5.3.0'
        content = b'versions fixture'
        pin = hashlib.sha1(f'blob {len(content)}\0'.encode()+content).hexdigest()
        payload = b'package fixture'
        pkg = ('sha256', hashlib.sha256(payload).hexdigest())
        members = [(root+'/build_files/build_environment/cmake/versions.cmake', content, 'file'),
                   (root+'/GNUmakefile', b'make', 'file'),
                   (root+'/build_files/utils/make_source_archive.py', b'archive', 'file'),
                   (root+'/COPYING', b'license', 'file'), ('packages/fixture.tar.gz', payload, 'file')]
        p = self.tar(members)
        spec = replace(P.sources[1], versions_blob=pin, package_samples=(("fixture.tar.gz", *pkg),))
        result = c.source_scan(p, spec)
        self.assertEqual(result['package_sample_checksums']['fixture.tar.gz']['digest'], pkg[1])
        self.assertEqual(result['package_inventory'][0]['path'], 'packages/fixture.tar.gz')
        with self.assertRaises(ValueError):
            c.source_scan(p, replace(spec, package_samples=(("fixture.tar.gz","sha256","a"*64),)))

    def test_transient_retry_and_no_403_retry(self):
        import urllib.error
        p = self.root/'download'
        def fail_then_pass(url, path, maximum, profile):
            if not path.exists() and not getattr(fail_then_pass, 'failed', False):
                fail_then_pass.failed = True
                path.write_bytes(b'partial')
                raise TimeoutError('fixture')
            self.assertFalse(path.exists())
            path.write_bytes(b'complete')
        with patch.object(c, '_download_once', side_effect=fail_then_pass) as call, patch.object(c.time, 'sleep'):
            c.download(P.archive_url, p, 100, P)
            self.assertEqual(call.call_count, 2)
        self.assertEqual(p.read_bytes(), b'complete')
        with patch.object(c, '_download_once', side_effect=urllib.error.HTTPError(P.archive_url, 403, 'forbidden', None, None)) as call:
            with self.assertRaises(urllib.error.HTTPError):
                c.download(P.archive_url, self.root/'403', 100, P)
            self.assertEqual(call.call_count, 1)


    def test_profile_rejects_retired_or_unreviewed_release(self):
        p = c.profile_for('5.3.0')
        lock = c.release_lock(Path(c.__file__).with_name('release-5.3.0-linux-x64.json'))
        self.assertEqual(lock['archive_url'], p.archive_url)
        self.assertEqual(p.archive_size, 406_944_100)
        self.assertEqual(p.sources[1].size, 2_454_963_464)
        for version in ('4.3.2', '5.3.1', '../5.3.0'):
            with self.assertRaises(ValueError):
                c.profile_for(version)
        with self.assertRaises(ValueError):
            c.official_checksum(f"{'a'*64} *blender-4.3.2-linux-x64.tar.xz\n".encode(), p)


    def approved_fixture(self):
        # Synthetic evidence exercises the readiness/transfer contracts; it does
        # not claim actual official source or Blender archive verification.
        context = self.root/'approved-context'
        context.mkdir()
        archive = context/P.archive
        archive.write_bytes(b'not a Blender binary: synthetic carrier fixture')
        profile = replace(P, archive_size=archive.stat().st_size)
        source_path = self.root/'source-receipt.json'
        sources = []
        for spec in profile.sources:
            versions = spec.root+'/build_files/build_environment/cmake/versions.cmake'
            sources.append({'url': c.SOURCE_BASE+spec.name, 'checksum_url': c.SOURCE_BASE+spec.name+'.md5sum',
                'bytes': spec.size, 'official_md5': 'a'*32, 'sha256': 'b'*64,
                'source_root': spec.root, 'tag_commit': spec.tag,
                'build_files_git_blob': {versions: spec.versions_blob,
                    spec.root+'/GNUmakefile': 'c'*40,
                    spec.root+'/build_files/utils/make_source_archive.py': 'd'*40},
                'license_paths': [spec.root+'/COPYING'],
                'package_inventory': [{'path': 'packages/'+n, 'bytes': 1} for n, _, _ in spec.package_samples],
                'package_sample_checksums': {n: {'algorithm': a, 'digest': d} for n, a, d in spec.package_samples}})
        source = {'schema': 1, 'sources': sources, 'scope': 'synthetic receipt test only'}
        c.write_json(source_path, source)
        self.lock.update(archive_sha256=c.sha256(archive), publication_enabled=True,
            corresponding_source={'receipt': source, 'equivalent_source_access': True, 'availability_responsibility': True})
        self.save_lock()
        license_path = context/'licenses.json'
        c.write_json(license_path, [{'path':'license/COPYING', 'sha256':'e'*64}])
        receipt = {'schema':1, 'version': profile.version, 'archive': profile.archive,
            'archive_sha256': self.lock['archive_sha256'], 'archive_bytes':archive.stat().st_size,
            'archive_url':profile.archive_url, 'checksum_url':profile.checksum_url,
            'checksum_file_sha256':'f'*64, 'version_output':f'Blender {profile.version}\n build hash: {profile.build_commit[:12]}',
            'licenses_sha256':c.sha256(license_path), 'corresponding_source':self.lock['corresponding_source'],
            'source_access':c.source_access_message(profile)}
        c.write_json(context/'receipt.json', receipt)
        consumer = self.root/'consumer.json'
        consumer_obj = c.load_json(Path(c.__file__).with_name('carrier.lock.json'))
        consumer_obj.update(enabled=False, manifest_digest=None, archive_sha256=None)
        consumer.write_text(json.dumps(consumer_obj))
        (self.root/'Dockerfile').write_text('FROM scratch\n')
        return profile, context, source_path, consumer

    def test_positive_readiness_and_wrong_source_or_commitments(self):
        profile, context, source, _ = self.approved_fixture()
        with patch.dict(c.PROFILES, {profile.version: profile}):
            self.assertTrue(c.publication_ready(self.release, context/'receipt.json', source))
            alternate = c.load_json(source)
            alternate['sources'][0]['sha256'] = 'e'*64
            bad = self.root/'alternate.json'
            c.write_json(bad, alternate)
            with self.assertRaises(ValueError):
                c.publication_ready(self.release, context/'receipt.json', bad)
            for field in ('equivalent_source_access', 'availability_responsibility'):
                self.lock['corresponding_source'][field] = False
                self.save_lock()
                with self.assertRaises(ValueError):
                    c.publication_ready(self.release, context/'receipt.json', source)
                self.lock['corresponding_source'][field] = True
                self.save_lock()

    def test_same_run_transfer_positive_and_negative_bindings(self):
        profile, context, source, consumer = self.approved_fixture()
        binding = c.transfer_binding('a'*40, '748', '1')
        artifact = self.root/'artifact'
        with patch.dict(c.PROFILES, {profile.version: profile}):
            c.stage_transfer(self.release, consumer, context, source, artifact, binding)
            destination = self.root/'publisher'
            c.verify_transfer(self.release, consumer, artifact, destination, binding)
            self.assertEqual((destination/'context'/profile.archive).read_bytes(), (context/profile.archive).read_bytes())
            self.assertEqual({p.name for p in (destination/'context').iterdir()},
                {profile.archive, 'receipt.json', 'licenses.json', 'Dockerfile'})
            for field, alternate in (('commit', 'b'*40), ('run_id', '749'), ('run_attempt', '2')):
                with self.subTest(field=field), self.assertRaises(ValueError):
                    c.verify_transfer(self.release, consumer, artifact, self.root/'bad', {**binding, field:alternate})
            self.assertFalse((self.root/'bad').exists())
            (artifact/profile.archive).write_bytes(b'tampered')
            with self.assertRaises(ValueError):
                c.verify_transfer(self.release, consumer, artifact, self.root/'bad', binding)
            # Even editing the unsigned transfer inventory cannot change the
            # archive hash independently pinned in the reviewed release lock.
            manifest = c.load_json(artifact/'transfer.json')
            manifest['files'][profile.archive] = c.transfer_records(artifact,(profile.archive,))[profile.archive]
            (artifact/'transfer.json').write_text(json.dumps(manifest))
            with self.assertRaises(ValueError):
                c.verify_transfer(self.release, consumer, artifact, self.root/'bad', binding)
            self.assertFalse((self.root/'bad').exists())
            self.lock['publication_enabled'] = False
            self.save_lock()
            with self.assertRaises(ValueError):
                c.stage_transfer(self.release, consumer, context, source, self.root/'disabled', binding)
            self.assertFalse((self.root/'disabled').exists())

    def test_same_run_transfer_receipt_and_inventory_negatives(self):
        profile, context, source, consumer = self.approved_fixture()
        binding = c.transfer_binding('a'*40, '748', '1')
        artifact = self.root/'artifact'
        with patch.dict(c.PROFILES, {profile.version: profile}):
            c.stage_transfer(self.release, consumer, context, source, artifact, binding)
            (artifact/'unexpected').write_bytes(b'also forbidden')
            with self.assertRaises(ValueError):
                c.verify_transfer(self.release, consumer, artifact, self.root/'bad', binding)
            (artifact/'unexpected').unlink()
            (artifact/'licenses.json').write_text('[]')
            manifest = c.load_json(artifact/'transfer.json')
            manifest['files']['licenses.json'] = c.transfer_records(artifact,('licenses.json',))['licenses.json']
            (artifact/'transfer.json').write_text(json.dumps(manifest))
            with self.assertRaises(ValueError):
                c.verify_transfer(self.release, consumer, artifact, self.root/'bad', binding)
            self.assertFalse((self.root/'bad').exists())


    def test_source_availability_only_checks_head_and_small_manifest(self):
        profile, _, _, _ = self.approved_fixture()
        records = self.lock['corresponding_source']['receipt']['sources']
        sizes = {r['url']:r['bytes'] for r in records}
        md5 = {r['checksum_url']:r['official_md5'] for r in records}
        def manifest_only(url, destination, maximum, actual_profile):
            self.assertIn(url, md5)
            self.assertEqual(maximum, c.MAX_CHECKSUM)
            self.assertEqual(actual_profile, profile)
            name = url.split('/')[-1].removesuffix('.md5sum')
            destination.write_text(f'{md5[url]}  {name}\n')
        with patch.dict(c.PROFILES, {profile.version:profile}), patch.object(c, 'source_head', side_effect=lambda url, _:sizes[url]) as head, patch.object(c, 'download', side_effect=manifest_only) as download:
            report = c.source_availability(self.release, self.root/'monitor-good')
            self.assertEqual(len(report['sources']), 2)
            self.assertEqual(head.call_count, 2)
            self.assertEqual(download.call_count, 2)
            self.assertTrue((self.root/'monitor-good'/'availability-receipt.json').is_file())
            self.assertIn('no source archive re-download', report['scope'])
        with patch.dict(c.PROFILES, {profile.version:profile}), patch.object(c, 'source_head', return_value=1), patch.object(c, 'download') as download:
            with self.assertRaises(ValueError):
                c.source_availability(self.release, self.root/'bad-length')
            download.assert_not_called()
            self.assertFalse((self.root/'bad-length'/'availability-receipt.json').exists())
        def wrong_md5(url, destination, maximum, actual_profile):
            destination.write_text(f"{'f'*32}  {url.split('/')[-1].removesuffix('.md5sum')}\n")
        with patch.dict(c.PROFILES, {profile.version:profile}), patch.object(c, 'source_head', side_effect=lambda url, _:sizes[url]), patch.object(c, 'download', side_effect=wrong_md5):
            with self.assertRaises(ValueError):
                c.source_availability(self.release, self.root/'bad-md5')
            self.assertFalse((self.root/'bad-md5'/'availability-receipt.json').exists())
        # Pausing new publication must not stop checks while old carrier bytes may be offered.
        self.lock['publication_enabled'] = False
        self.save_lock()
        with patch.dict(c.PROFILES, {profile.version:profile}), patch.object(c, 'source_head', side_effect=lambda url, _:sizes[url]) as head, patch.object(c, 'download', side_effect=manifest_only) as download:
            self.assertEqual(len(c.source_availability(self.release,self.root/'paused-monitor')['sources']), 2)
            self.assertEqual(head.call_count, 2); self.assertEqual(download.call_count, 2)
        # Only the never-published bootstrap has no source commitment to monitor.
        self.lock.update(archive_sha256=None, corresponding_source=None)
        self.save_lock()
        with patch.object(c, 'source_head') as head, patch.object(c, 'download') as download:
            self.assertIsNone(c.source_availability(self.release,self.root/'bootstrap-monitor'))
            head.assert_not_called(); download.assert_not_called()

    def test_source_head_never_gets_archive_body(self):
        from unittest.mock import MagicMock
        spec = P.sources[1]
        url = c.SOURCE_BASE+spec.name
        response = MagicMock()
        response.__enter__.return_value = response
        response.status = 200
        response.geturl.return_value = url
        response.headers = {'Content-Length':str(spec.size)}
        opener = MagicMock()
        opener.open.return_value = response
        with patch.object(c.urllib.request, 'build_opener',return_value=opener):
            self.assertEqual(c.source_head(url,P),spec.size)
            self.assertEqual(opener.open.call_args.args[0].get_method(),'HEAD')
            response.read.assert_not_called()
            response.headers = {}
            with self.assertRaises(ValueError):
                c.source_head(url,P)
        with self.assertRaises(ValueError):
            c.source_head('https://example.org/source',P)


    def test_publisher_requires_one_id_and_flat_pinned_action_layout(self):
        path = Path(c.__file__).resolve().parents[2]/'.github/workflows/publish-blender-carrier.yml'
        workflow = path.read_text(encoding='utf-8')
        publisher = workflow.split('  publish:\n', 1)[1]
        guard = '[[ "$VERIFIED_ARTIFACT_ID" =~ ^[1-9][0-9]*$ ]]'
        self.assertLess(publisher.index(guard),publisher.index('actions/download-artifact@d3f86a106a0bac45b974a628896c90dbdf5c8093'))
        download = publisher.split('actions/download-artifact@d3f86a106a0bac45b974a628896c90dbdf5c8093',1)[1].split('      - name:',1)[0]
        self.assertIn("artifact-ids: ${{ needs['verify-main'].outputs['artifact-id'] }}",download)
        self.assertIn('merge-multiple: true',download)
        self.assertIn('path: ${{ runner.temp }}/blender-verified-artifact',download)
        for other in ('name:', 'pattern:', 'github-token:', 'repository:', 'run-id:'):
            self.assertNotIn(other,download)
        for value in ('17922148507','1','1,2','','0','-1',' 1','1.2','1x'):
            result=subprocess.run(['bash','-c',guard],env={'VERIFIED_ARTIFACT_ID':value},capture_output=True)
            self.assertEqual(result.returncode==0,value in ('17922148507','1'))

    def test_transfer_rejects_named_subdirectory_layout(self):
        profile, context, source, consumer = self.approved_fixture()
        binding = c.transfer_binding('a'*40,'748','1')
        parent = self.root/'downloaded'
        parent.mkdir()
        nested = parent/'blender-verified-748-1-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'
        with patch.dict(c.PROFILES,{profile.version:profile}):
            c.stage_transfer(self.release,consumer,context,source,nested,binding)
            # Artifact ID download's default layout adds a directory. Do not
            # silently recurse or search for an alternate archive.
            with self.assertRaisesRegex(ValueError,'unexpected same-run artifact contents'):
                c.verify_transfer(self.release,consumer,parent,self.root/'bad',binding)
            self.assertFalse((self.root/'bad').exists())



if __name__ == '__main__':
    unittest.main()
