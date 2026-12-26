"""Blender archive carrier bootstrap; only official, bounded, checked inputs."""
import argparse
from dataclasses import dataclass
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import tarfile
import time
import urllib.error
import urllib.request

IMAGE = "ghcr.io/yscgreedy/reachinstockings-blender-carrier"
MAX_ARCHIVE = 1024 ** 3
MAX_EXPANDED = 4 * 1024 ** 3
MAX_MEMBERS = 200_000
MAX_CHECKSUM = 64 * 1024
SOURCE_BASE = "https://download.blender.org/source/"


@dataclass(frozen=True)
class SourceArchive:
    name: str
    size: int
    root: str
    tag: str
    versions_blob: str
    package_samples: tuple[tuple[str, str, str], ...] = ()


@dataclass(frozen=True)
class ReleaseProfile:
    version: str
    build_commit: str
    sources: tuple[SourceArchive, ...]
    archive_size: int | None = None

    @property
    def root(self):
        return f"blender-{self.version}-linux-x64"

    @property
    def archive(self):
        return f"{self.root}.tar.xz"

    @property
    def base(self):
        major_minor = self.version.rsplit(".", 1)[0]
        return f"https://download.blender.org/release/Blender{major_minor}/"

    @property
    def archive_url(self):
        return self.base + self.archive

    @property
    def checksum_url(self):
        return self.base + f"blender-{self.version}.sha256"

    @property
    def allowed_urls(self):
        return {self.archive_url, self.checksum_url} | {
            SOURCE_BASE + source.name + suffix for source in self.sources for suffix in ("", ".md5sum")}


PROFILE_530 = ReleaseProfile(
    "5.3.0", "02f0899d78e374b63e7181d9061e1f7ab03419cc", (
        SourceArchive("blender-5.3.0.tar.xz", 96_142_896, "blender-5.3.0",
                      "02f0899d78e374b63e7181d9061e1f7ab03419cc", "e180ded4d38da48bdd652db464217348d932e9c5"),
        SourceArchive("blender-with-libraries-5.3.0.tar.xz", 2_454_963_464, "blender-5.3.0",
                      "02f0899d78e374b63e7181d9061e1f7ab03419cc", "e180ded4d38da48bdd652db464217348d932e9c5", (
                          ("zlib-1.3.1.tar.gz", "md5", "9855b6d802d7fe5b7bd5b196a2271655"),
                          ("Python-3.13.13.tar.xz", "md5", "3a19dd420883dd599728c9dd07c141e7"),
                          ("ffmpeg-8.1.tar.bz2", "sha256", "c07039598df7d64d3c8b42c4e25b1959fc908621c6f6c2946881133f3b27eda2"),
                      )),
    ), archive_size=406_944_100)
PROFILES = {PROFILE_530.version: PROFILE_530}


def profile_for(version):
    try:
        return PROFILES[version]
    except (KeyError, TypeError):
        raise ValueError("unsupported/unreviewed Blender release profile") from None

HEX = re.compile(r"[0-9a-f]{64}\Z", re.ASCII)


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def digest(value, nullable=False):
    if value is None and nullable:
        return None
    if not isinstance(value, str) or not HEX.fullmatch(value):
        raise ValueError("expected a lowercase 64-digit SHA-256")
    return value


def load_json(path):
    def unique(pairs):
        out = {}
        for key, value in pairs:
            if key in out:
                raise ValueError(f"duplicate JSON key: {key}")
            out[key] = value
        return out
    return json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique)


def write_json(path, value):
    with path.open("x", encoding="utf-8") as stream:
        json.dump(value, stream, indent=2, sort_keys=True, allow_nan=False)
        stream.write("\n")


def release_lock(path):
    lock = load_json(path)
    profile = profile_for(lock.get("version"))
    expected = {"schema": 1, "version": profile.version, "platform": "linux-x64",
                "archive": profile.archive, "archive_url": profile.archive_url,
                "checksum_url": profile.checksum_url}
    if set(lock) != set(expected) | {"archive_sha256", "publication_enabled", "corresponding_source"}:
        raise ValueError("unexpected release lock fields")
    if any(lock[key] != value for key, value in expected.items()):
        raise ValueError("unexpected release identity")
    digest(lock["archive_sha256"], nullable=True)
    if type(lock["publication_enabled"]) is not bool:
        raise ValueError("publication_enabled must be boolean")
    return lock


def consumer_lock(path):
    lock = load_json(path)
    if set(lock) != {"schema", "enabled", "version", "image", "manifest_digest", "archive_sha256"}:
        raise ValueError("unexpected carrier lock fields")
    if lock["schema"] != 1 or type(lock["enabled"]) is not bool or lock["image"] != IMAGE:
        raise ValueError("unexpected carrier identity")
    profile_for(lock["version"])
    if lock["enabled"]:
        md = lock["manifest_digest"]
        if not isinstance(md, str) or not md.startswith("sha256:"):
            raise ValueError("immutable manifest digest required")
        digest(md.removeprefix("sha256:"))
        digest(lock["archive_sha256"])
    elif lock["manifest_digest"] is not None or lock["archive_sha256"] is not None:
        raise ValueError("disabled consumer must not imply a published image")
    return lock


def official_checksum(data, profile):
    rows = []
    for raw in data.decode("ascii").splitlines():
        # Official checksum uses sha256sum text format (space or binary marker).
        fields = raw.split()
        if len(fields) >= 2 and fields[1].removeprefix("*") == profile.archive:
            if len(fields) != 2:
                raise ValueError("malformed archive checksum row")
            rows.append(digest(fields[0]))
    if len(rows) != 1:
        raise ValueError("official checksum must contain exactly one archive row")
    return rows[0]


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        # Do not follow a mirror, protocol downgrade, or different release path.
        raise ValueError(f"official URL unexpectedly redirected ({code})")


def _download_once(url, destination, maximum, profile):
    if url not in profile.allowed_urls:
        raise ValueError("not an approved official release URL")
    opener = urllib.request.build_opener(NoRedirect())
    request = urllib.request.Request(url, headers={"User-Agent": "ReachinStockings CI verification"})
    with opener.open(request, timeout=60) as response, destination.open("xb") as out:
        if response.geturl() != url or response.status != 200:
            raise ValueError("unexpected official response")
        declared = response.headers.get("Content-Length")
        if declared is not None and not 0 < int(declared) <= maximum:
            raise ValueError("invalid or oversized HTTP length")
        total = 0
        while chunk := response.read(1024 * 1024):
            total += len(chunk)
            if total > maximum:
                raise ValueError("download size exceeds limit")
            out.write(chunk)
        if total == 0 or (declared is not None and total != int(declared)):
            raise ValueError("incomplete response")


def download(url, destination, maximum, profile):
    if destination.exists() or destination.is_symlink():
        raise ValueError("download destination already exists")
    # Retry only transient transport failures; never bypass 403, redirects,
    # nonofficial URLs, wrong lengths or hashes with a mirror.
    for attempt in range(3):
        try:
            _download_once(url, destination, maximum, profile)
            return
        except urllib.error.HTTPError as exc:
            if exc.code not in (408, 429, 500, 502, 503, 504) or attempt == 2:
                raise
        except (urllib.error.URLError, TimeoutError, ConnectionError):
            if attempt == 2:
                raise
        if destination.exists():
            destination.unlink()
        time.sleep(2 ** attempt)


def check_archive(path, expected):
    digest(expected)
    if not path.is_file() or path.is_symlink() or not 0 < path.stat().st_size <= MAX_ARCHIVE:
        raise ValueError("invalid or oversized archive")
    if sha256(path) != expected:
        raise ValueError("archive SHA-256 mismatch")


def member_path(name, profile):
    p = PurePosixPath(name)
    if not p.parts or p.parts[0] != profile.root or p.is_absolute() or ".." in p.parts or "\\" in name:
        raise ValueError(f"unexpected tar path: {name!r}")
    return p


def extract_archive(path, destination, profile):
    destination.mkdir(exist_ok=False)
    with tarfile.open(path, mode="r:xz") as tar:
        seen = set()
        count = size = 0
        for member in tar:
            p = member_path(member.name, profile)
            if p in seen:
                raise ValueError(f"duplicate archive path: {p}")
            seen.add(p)
            count += 1
            size += member.size
            if count > MAX_MEMBERS or not 0 <= size <= MAX_EXPANDED:
                raise ValueError("expanded archive exceeds limits")
            if not (member.isdir() or member.isfile() or member.issym() or member.islnk()):
                raise ValueError(f"unsupported archive member: {p}")
            if member.issym() or member.islnk():
                target = PurePosixPath(member.linkname)
                if target.is_absolute() or "\\" in member.linkname:
                    raise ValueError("unsafe archive link")
                resolved = ((destination / p).parent / target if member.issym()
                            else destination / target).resolve()
                if not resolved.is_relative_to((destination / profile.root).resolve()):
                    raise ValueError("archive link escapes Blender root")
            # Python's data filter also disallows escaping via preceding links and special files.
            tar.extract(member, destination, filter="data", set_attrs=True)
    root = destination / profile.root
    executable = root / "blender"
    if not executable.is_file() or executable.is_symlink() or not os.access(executable, os.X_OK):
        raise ValueError("archive lacks a regular executable Blender")
    return root


def licenses(root):
    results = []
    for path in sorted(root.rglob("*")):
        rel = path.relative_to(root)
        # Keep names and checksums, not a second copy of bundled license contents.
        if path.is_file() and not path.is_symlink() and ("license" in rel.parts[0].lower()
                                                      or "license" in path.name.lower()
                                                      or "copyright" in path.name.lower()):
            results.append({"path": rel.as_posix(), "sha256": sha256(path)})
    if not results:
        raise ValueError("no bundled license inventory found")
    return results


def validate_version_output(output, profile):
    if not isinstance(output, str) or not output or output.splitlines()[0].strip() != f"Blender {profile.version}":
        raise ValueError("wrong Blender version after checked extraction")
    build_hash = re.search(r"^\s*build hash:\s*([0-9a-f]+)\s*$", output, re.MULTILINE)
    if not build_hash or build_hash.group(1) != profile.build_commit[:12]:
        raise ValueError("unexpected Blender source build hash")


def blender_version(root, profile):
    result = subprocess.run([str(root / "blender"), "--version"], check=True,
                            capture_output=True, text=True, timeout=60)
    output = result.stdout.strip()
    validate_version_output(output, profile)
    return output


def source_access_message(profile):
    return ("Corresponding source: " + ", ".join(SOURCE_BASE + source.name for source in profile.sources)
            + "; see verified source manifest and bundled licenses. Source access must remain equivalent and no-cost while distributing this carrier.")


def prepare(release, consumer, root):
    lock = release_lock(release)
    profile = profile_for(lock["version"])
    carrier = consumer_lock(consumer)
    if carrier["version"] != profile.version or (carrier["enabled"] and carrier["archive_sha256"] != lock["archive_sha256"]):
        raise ValueError("consumer release identity/pin differs from release")
    root.mkdir(exist_ok=False)
    context = root / "context"
    context.mkdir()
    checksum_path = root / "official.sha256"
    download(profile.checksum_url, checksum_path, MAX_CHECKSUM, profile)
    expected = official_checksum(checksum_path.read_bytes(), profile)
    if lock["archive_sha256"] is not None and lock["archive_sha256"] != expected:
        raise ValueError("official checksum no longer matches pinned archive")
    archive = context / profile.archive
    download(profile.archive_url, archive, profile.archive_size or MAX_ARCHIVE, profile)
    check_archive(archive, expected)
    if profile.archive_size is not None and archive.stat().st_size != profile.archive_size:
        raise ValueError("archive size differs from official release index")
    blender_root = extract_archive(archive, root / "extracted", profile)
    inventory = licenses(blender_root)
    write_json(context / "licenses.json", inventory)
    receipt = {"schema": 1, "version": profile.version, "archive": profile.archive, "archive_sha256": expected,
               "archive_bytes": archive.stat().st_size, "archive_url": profile.archive_url,
               "checksum_url": profile.checksum_url, "checksum_file_sha256": sha256(checksum_path),
               "version_output": blender_version(blender_root, profile),
               "licenses_sha256": sha256(context / "licenses.json"),
               "corresponding_source": lock["corresponding_source"],
               "source_access": source_access_message(profile)}
    write_json(context / "receipt.json", receipt)
    shutil.copyfile(release.parent / "Dockerfile", context / "Dockerfile")
    print(json.dumps(receipt, sort_keys=True))
    return receipt


def verify_readback(context, readback):
    receipt = load_json(context / "receipt.json")
    profile = profile_for(receipt["version"])
    if receipt["archive"] != profile.archive:
        raise ValueError("unexpected carrier archive identity")
    if {p.name for p in readback.iterdir()} != {profile.archive, "receipt.json", "licenses.json"}:
        raise ValueError("unexpected carrier file inventory")
    if any(p.is_symlink() or not p.is_file() for p in readback.iterdir()):
        raise ValueError("carrier entries must be regular files")
    for name in ("receipt.json", "licenses.json"):
        if (context / name).read_bytes() != (readback / name).read_bytes():
            raise ValueError(f"carrier metadata mismatch: {name}")
    check_archive(readback / profile.archive, receipt["archive_sha256"])
    if (readback / profile.archive).stat().st_size != receipt["archive_bytes"]:
        raise ValueError("carrier archive size mismatch")
    if sha256(readback / "licenses.json") != receipt["licenses_sha256"]:
        raise ValueError("carrier licenses hash mismatch")
    print(f"carrier readback verified: {receipt['archive_sha256']}")


def file_md5(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, lambda: hashlib.md5(usedforsecurity=False)).hexdigest()


def source_checksum(data, name):
    match = re.fullmatch(r"([0-9a-f]{32})  " + re.escape(name) + r"\n", data.decode("ascii"))
    if not match:
        raise ValueError("unexpected official source checksum row")
    return match.group(1)


def source_scan(path, source):
    source_root = source.root
    package_samples = {n: (a, d) for n, a, d in source.package_samples}
    packages_required = bool(package_samples)
    versions = source_root + "/build_files/build_environment/cmake/versions.cmake"
    makefile = source_root + "/GNUmakefile"
    archive_script = source_root + "/build_files/utils/make_source_archive.py"
    required = {versions, makefile, archive_script}
    found = {}
    packages = []
    samples = {}
    license_paths = []
    seen = set()
    count = total = 0
    with tarfile.open(path, "r|xz") as tar:
        for member in tar:
            name = PurePosixPath(member.name)
            if name.is_absolute() or not name.parts or ".." in name.parts or "\\" in member.name:
                raise ValueError("unsafe source archive path")
            if name.parts[0] not in ({source_root, "packages"} if packages_required else {source_root}):
                raise ValueError("unexpected source archive root")
            key = name.as_posix()
            if key in seen:
                raise ValueError("duplicate source archive member")
            seen.add(key)
            count += 1
            total += member.size
            if count > 400_000 or not 0 <= total <= 8 * 1024 ** 3:
                raise ValueError("source archive scan limits exceeded")
            if key in required:
                if not member.isfile() or not 0 < member.size <= 2 * 1024 ** 2:
                    raise ValueError("invalid source build file")
                data = tar.extractfile(member).read()
                found[key] = hashlib.sha1(f"blob {len(data)}\0".encode() + data).hexdigest()
            if name.parts[0] == "packages" and member.isfile():
                packages.append({"path": key, "bytes": member.size})
                if name.name in package_samples:
                    if name.name in samples:
                        raise ValueError("duplicate source package sample")
                    algo, expected = package_samples[name.name]
                    stream = tar.extractfile(member)
                    actual = hashlib.file_digest(stream, lambda: hashlib.new(algo, usedforsecurity=False)).hexdigest()
                    if actual != expected:
                        raise ValueError(f"source package checksum mismatch: {name.name}")
                    samples[name.name] = {"algorithm": algo, "digest": actual}
            if name.parts[0] == source_root and member.isfile() and ("license" in name.name.lower() or "copying" in name.name.lower()) and len(name.parts) <= 3:
                license_paths.append(key)
    if set(found) != required or found[versions] != source.versions_blob or not license_paths:
        raise ValueError("source build manifest or license inventory mismatch")
    if packages_required and (not packages or set(samples) != set(package_samples)):
        raise ValueError("with-libraries archive missing required package evidence")
    if not packages_required and packages:
        raise ValueError("unexpected dependency package inventory")
    return {"source_root": source_root, "tag_commit": source.tag,
            "build_files_git_blob": found, "license_paths": sorted(license_paths),
            "package_inventory": sorted(packages, key=lambda row: row["path"]),
            "package_sample_checksums": samples}


def prepare_sources(root, profile):
    root.mkdir(exist_ok=False)
    records = []
    for source in profile.sources:
        name, size = source.name, source.size
        path = root / name
        checksum_path = root / (name + ".md5sum")
        download(SOURCE_BASE + name + ".md5sum", checksum_path, MAX_CHECKSUM, profile)
        expected_md5 = source_checksum(checksum_path.read_bytes(), name)
        download(SOURCE_BASE + name, path, size, profile)
        if path.stat().st_size != size or file_md5(path) != expected_md5:
            raise ValueError(f"official source size/checksum mismatch: {name}")
        record = {"url": SOURCE_BASE + name, "checksum_url": SOURCE_BASE + name + ".md5sum",
                  "bytes": size, "official_md5": expected_md5, "sha256": sha256(path)}
        record.update(source_scan(path, source))
        records.append(record)
    receipt = {"schema": 1, "sources": records,
               "scope": "official release source archives; package sample hashes checked; no legal approval implied"}
    write_json(root / "source-receipt.json", receipt)
    print(json.dumps(receipt, sort_keys=True))


def validate_source_receipt(source, profile):
    if not isinstance(source, dict) or set(source) != {"schema", "sources", "scope"} or source["schema"] != 1:
        raise ValueError("unexpected corresponding-source receipt schema")
    records = source["sources"]
    if not isinstance(records, list) or len(records) != len(profile.sources):
        raise ValueError("incomplete corresponding-source receipt")
    for record, spec in zip(records, profile.sources, strict=True):
        name, size, root = spec.name, spec.size, spec.root
        if (record["url"] != SOURCE_BASE + name or record["checksum_url"] != SOURCE_BASE + name + ".md5sum"
                or record["bytes"] != size or record["source_root"] != root or record["tag_commit"] != spec.tag):
            raise ValueError("unexpected source archive identity")
        digest(record["sha256"])
        if not re.fullmatch(r"[0-9a-f]{32}", record["official_md5"]):
            raise ValueError("invalid official source MD5")
        versions = root + "/build_files/build_environment/cmake/versions.cmake"
        build_files = record["build_files_git_blob"]
        if set(build_files) != {versions, root + "/GNUmakefile", root + "/build_files/utils/make_source_archive.py"} or build_files[versions] != spec.versions_blob:
            raise ValueError("source build environment mismatch")
        if any(not re.fullmatch(r"[0-9a-f]{40}", h) for h in build_files.values()):
            raise ValueError("invalid source build file blob")
        if not record["license_paths"]:
            raise ValueError("missing source license inventory")
        packages = record["package_inventory"]
        samples = record["package_sample_checksums"]
        if spec.package_samples:
            expected_samples = {n: {"algorithm": a, "digest": d} for n, a, d in spec.package_samples}
            if not packages or samples != expected_samples:
                raise ValueError("incomplete dependency source inventory")
        elif packages or samples:
            raise ValueError("unexpected plain source package inventory")


def approved_source_receipt(lock):
    source = lock["corresponding_source"]
    if not isinstance(source, dict) or set(source) != {"receipt", "equivalent_source_access", "availability_responsibility"}:
        raise ValueError("publisher requires reviewed corresponding-source manifest")
    if source["equivalent_source_access"] is not True or source["availability_responsibility"] is not True:
        raise ValueError("publisher requires explicit equivalent access and availability commitment")
    validate_source_receipt(source["receipt"], profile_for(lock["version"]))
    return source["receipt"]


def publication_ready(release, receipt, source_receipt):
    lock = release_lock(release)
    verified = load_json(receipt)
    if lock["publication_enabled"] is False:
        print("publication disabled: no corresponding-source approval or registry publication")
        return False
    if lock["archive_sha256"] is None or lock["archive_sha256"] != verified["archive_sha256"]:
        raise ValueError("publisher requires exact pinned archive SHA-256")
    pinned_source = approved_source_receipt(lock)
    if source_receipt is None:
        raise ValueError("missing fresh corresponding-source receipt")
    actual_source = load_json(source_receipt)
    validate_source_receipt(actual_source, profile_for(lock["version"]))
    if pinned_source != actual_source:
        raise ValueError("pinned corresponding-source evidence does not match fresh verification")
    return True


def source_head(url, profile):
    if url not in {SOURCE_BASE + source.name for source in profile.sources}:
        raise ValueError("not an approved official source archive URL")
    opener = urllib.request.build_opener(NoRedirect())
    request = urllib.request.Request(url, method="HEAD", headers={"User-Agent": "ReachinStockings source availability verification"})
    with opener.open(request, timeout=60) as response:
        if response.status != 200 or response.geturl() != url:
            raise ValueError("official source HEAD response mismatch")
        length = response.headers.get("Content-Length")
        if length is None or not length.isascii() or not length.isdecimal():
            raise ValueError("official source HEAD missing content length")
        return int(length)


def source_availability(release, root):
    lock = release_lock(release)
    if lock["publication_enabled"] is False and lock["corresponding_source"] is None:
        print("never-published bootstrap: source availability monitor not applicable")
        return None
    profile = profile_for(lock["version"])
    pinned = approved_source_receipt(lock)
    root.mkdir(exist_ok=False)
    results = []
    for record, spec in zip(pinned["sources"], profile.sources, strict=True):
        url = SOURCE_BASE + spec.name
        result = source_head(url, profile)
        if result != record["bytes"]:
            raise ValueError(f"official source content length changed: {spec.name}")
        checksum_path = root / (spec.name + ".md5sum")
        download(url + ".md5sum", checksum_path, MAX_CHECKSUM, profile)
        observed = source_checksum(checksum_path.read_bytes(), spec.name)
        if observed != record["official_md5"]:
            raise ValueError(f"official source checksum changed: {spec.name}")
        results.append({"url": url, "content_length": result, "official_md5": observed})
    report = {"schema": 1, "checked_utc": datetime.now(timezone.utc).isoformat(),
              "scope": "official source HEAD length and exact checksum manifest; no source archive re-download or new archive-byte hash", "sources": results}
    write_json(root / "availability-receipt.json", report)
    print(json.dumps(report, sort_keys=True))
    return report


def transfer_binding(commit, run_id, run_attempt):
    if not re.fullmatch(r"[0-9a-f]{40}", commit) or not re.fullmatch(r"[1-9][0-9]*", run_id) or not re.fullmatch(r"[1-9][0-9]*", run_attempt):
        raise ValueError("invalid workflow-run binding")
    return {"commit": commit, "run_id": run_id, "run_attempt": run_attempt}


def regular_file(path):
    if not path.is_file() or path.is_symlink():
        raise ValueError(f"expected a regular artifact file: {path.name}")
    return path


def transfer_records(directory, names):
    records = {}
    for name in names:
        path = regular_file(directory / name)
        records[name] = {"bytes": path.stat().st_size, "sha256": sha256(path)}
    return records


def validate_verified_archive(release, consumer, directory, source_receipt):
    lock = release_lock(release)
    profile = profile_for(lock["version"])
    carrier = consumer_lock(consumer)
    if carrier["version"] != profile.version or (carrier["enabled"] and carrier["archive_sha256"] != lock["archive_sha256"]):
        raise ValueError("carrier lock differs from verified release")
    receipt_path = regular_file(directory / "receipt.json")
    receipt = load_json(receipt_path)
    if not publication_ready(release, receipt_path, source_receipt):
        raise ValueError("publication disabled; refusing binary artifact transfer")
    if (receipt["schema"] != 1 or receipt["version"] != profile.version or receipt["archive"] != profile.archive
            or receipt["archive_url"] != profile.archive_url or receipt["checksum_url"] != profile.checksum_url
            or receipt["corresponding_source"] != lock["corresponding_source"]
            or receipt["source_access"] != source_access_message(profile)):
        raise ValueError("artifact release metadata mismatch")
    validate_version_output(receipt["version_output"], profile)
    digest(receipt["checksum_file_sha256"])
    archive = regular_file(directory / profile.archive)
    check_archive(archive, lock["archive_sha256"])
    if (archive.stat().st_size != receipt["archive_bytes"]
            or (profile.archive_size is not None and archive.stat().st_size != profile.archive_size)):
        raise ValueError("verified artifact size mismatch")
    license_path = regular_file(directory / "licenses.json")
    if sha256(license_path) != digest(receipt["licenses_sha256"]) or not load_json(license_path):
        raise ValueError("verified artifact license inventory mismatch")
    return profile


def stage_transfer(release, consumer, context, source_receipt, destination, binding):
    # This runs in the read-only trusted verification job after actual extraction,
    # version execution, source verification and scratch readback, never on PRs.
    profile = validate_verified_archive(release, consumer, context, regular_file(source_receipt))
    destination.mkdir(exist_ok=False)
    names = (profile.archive, "receipt.json", "licenses.json")
    for name in names:
        shutil.copyfile(context / name, destination / name)
    shutil.copyfile(source_receipt, destination / "source-receipt.json")
    validate_verified_archive(release, consumer, destination, destination / "source-receipt.json")
    records = transfer_records(destination, (*names, "source-receipt.json"))
    write_json(destination / "transfer.json", {"schema": 1, **binding, "version": profile.version, "files": records})


def verify_transfer(release, consumer, artifact, destination, binding):
    # No downloaded binary or build script is executed here. The archive is data.
    lock = release_lock(release)
    profile = profile_for(lock["version"])
    names = (profile.archive, "receipt.json", "licenses.json", "source-receipt.json")
    if {p.name for p in artifact.iterdir()} != {*names, "transfer.json"}:
        raise ValueError("unexpected same-run artifact contents")
    manifest = load_json(regular_file(artifact / "transfer.json"))
    expected = {"schema": 1, **binding, "version": profile.version, "files": transfer_records(artifact, names)}
    if manifest != expected:
        raise ValueError("same-run artifact metadata/hash mismatch")
    validate_verified_archive(release, consumer, artifact, regular_file(artifact / "source-receipt.json"))
    destination.mkdir(exist_ok=False)
    context = destination / "context"
    context.mkdir()
    for name in (profile.archive, "receipt.json", "licenses.json"):
        shutil.copyfile(artifact / name, context / name)
    shutil.copyfile(release.parent / "Dockerfile", context / "Dockerfile")
    print(f"verified same-run artifact: {lock['archive_sha256']}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    subs = parser.add_subparsers(dest="command", required=True)
    p = subs.add_parser("prepare")
    p.add_argument("--release", type=Path, required=True)
    p.add_argument("--consumer", type=Path, required=True)
    p.add_argument("--root", type=Path, required=True)
    p = subs.add_parser("readback")
    p.add_argument("--context", type=Path, required=True)
    p.add_argument("--readback", type=Path, required=True)
    p = subs.add_parser("prepare-sources")
    p.add_argument("--release", type=Path, required=True)
    p.add_argument("--root", type=Path, required=True)
    p = subs.add_parser("publication-ready")
    p.add_argument("--release", type=Path, required=True)
    p.add_argument("--receipt", type=Path, required=True)
    p.add_argument("--source-receipt", type=Path)
    p.add_argument("--github-output", type=Path, required=True)
    p = subs.add_parser("source-availability")
    p.add_argument("--release", type=Path, required=True)
    p.add_argument("--root", type=Path, required=True)
    for command in ("stage-transfer", "verify-transfer"):
        p = subs.add_parser(command)
        p.add_argument("--release", type=Path, required=True)
        p.add_argument("--consumer", type=Path, required=True)
        p.add_argument("--out", type=Path, required=True)
        p.add_argument("--commit", required=True)
        p.add_argument("--run-id", required=True)
        p.add_argument("--run-attempt", required=True)
        if command == "stage-transfer":
            p.add_argument("--context", type=Path, required=True)
            p.add_argument("--source-receipt", type=Path, required=True)
        else:
            p.add_argument("--artifact", type=Path, required=True)
    args = parser.parse_args()
    if args.command == "prepare":
        prepare(args.release, args.consumer, args.root)
    elif args.command == "readback":
        verify_readback(args.context, args.readback)
    elif args.command == "prepare-sources":
        prepare_sources(args.root, profile_for(release_lock(args.release)["version"]))
    elif args.command == "source-availability":
        source_availability(args.release, args.root)
    elif args.command == "stage-transfer":
        stage_transfer(args.release, args.consumer, args.context, args.source_receipt, args.out,
                       transfer_binding(args.commit, args.run_id, args.run_attempt))
    elif args.command == "verify-transfer":
        verify_transfer(args.release, args.consumer, args.artifact, args.out,
                        transfer_binding(args.commit, args.run_id, args.run_attempt))
    else:
        ready = publication_ready(args.release, args.receipt, args.source_receipt)
        with args.github_output.open("a", encoding="utf-8") as stream:
            stream.write(f"ready={str(ready).lower()}\n")


if __name__ == "__main__":
    main()
