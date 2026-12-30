"""Verify an inert, digest-pinned Blender carrier before host execution."""
import argparse
import contextlib
import os
import sys
from pathlib import Path

from carrier import (SOURCE_BASE, approved_source_receipt, blender_version,
                     check_archive, consumer_lock, digest, extract_archive,
                     licenses, load_json, prepare, profile_for, regular_file, release_lock,
                     sha256, source_access_message, validate_version_output, write_json)


def locked_release(release_path, consumer_path):
    release = release_lock(release_path)
    consumer = consumer_lock(consumer_path)
    profile = profile_for(release["version"])
    if not consumer["enabled"]:
        raise ValueError("immutable carrier consumer not enabled")
    if (release["archive_sha256"] is None or consumer["archive_sha256"] != release["archive_sha256"]
            or consumer["version"] != profile.version):
        raise ValueError("consumer release identity/archive pin mismatch")
    approved_source_receipt(release)
    return release, consumer, profile


def locked_ref(release_path, consumer_path):
    _, consumer, _ = locked_release(release_path, consumer_path)
    return consumer["image"] + "@" + consumer["manifest_digest"]


def expected_labels(release):
    expected = {'org.opencontainers.image.source': 'https://github.com/Yscgreedy/ReachinStockings',
                'org.opencontainers.image.documentation': 'https://github.com/Yscgreedy/ReachinStockings/blob/main/ci/blender/README.md',
                'io.reachinstockings.blender.license-info': 'https://www.blender.org/about/license/'}
    sources = approved_source_receipt(release)["sources"]
    for kind, record in zip(("plain", "complete"), sources, strict=True):
        expected[f"io.reachinstockings.blender.source.{kind}.url"] = record["url"]
        expected[f"io.reachinstockings.blender.source.{kind}.sha256"] = record["sha256"]
    return expected


def verify_and_extract(release_path, consumer_path, carrier_directory, pulled_ref,
                       labels_path, destination):
    release, consumer, profile = locked_release(release_path, consumer_path)
    expected_ref = consumer["image"] + "@" + consumer["manifest_digest"]
    if pulled_ref != expected_ref:
        raise ValueError("actual pulled manifest reference differs from immutable lock")
    names = {profile.archive, "receipt.json", "licenses.json"}
    if {path.name for path in carrier_directory.iterdir()} != names:
        raise ValueError("unexpected stopped-carrier inventory")
    archive = regular_file(carrier_directory / profile.archive)
    receipt = load_json(regular_file(carrier_directory / "receipt.json"))
    license_path = regular_file(carrier_directory / "licenses.json")
    if (receipt["schema"] != 1 or receipt["version"] != profile.version
            or receipt["archive"] != profile.archive or receipt["archive_url"] != profile.archive_url
            or receipt["checksum_url"] != profile.checksum_url
            or receipt["archive_sha256"] != release["archive_sha256"]
            or receipt["corresponding_source"] != release["corresponding_source"]
            or receipt["source_access"] != source_access_message(profile)):
        raise ValueError("carrier metadata differs from reviewed release/source lock")
    digest(receipt["checksum_file_sha256"])
    validate_version_output(receipt["version_output"], profile)
    expected = expected_labels(release)
    labels = load_json(regular_file(labels_path))
    if not isinstance(labels, dict) or any(labels.get(key) != value for key, value in expected.items()):
        raise ValueError("carrier OCI source labels differ from reviewed lock")
    check_archive(archive, release["archive_sha256"])
    if archive.stat().st_size != receipt["archive_bytes"] or (profile.archive_size is not None and archive.stat().st_size != profile.archive_size):
        raise ValueError("carrier archive length mismatch")
    if sha256(license_path) != digest(receipt["licenses_sha256"]):
        raise ValueError("carrier license inventory SHA-256 mismatch")
    inventory = load_json(license_path)
    if not isinstance(inventory, list) or not inventory:
        raise ValueError("carrier missing license inventory")
    # Only verified archive bytes enter the fresh extraction directory.
    destination.mkdir(exist_ok=False)
    root = extract_archive(archive, destination / "extracted", profile)
    if licenses(root) != inventory:
        raise ValueError("carrier inventory differs from actual extracted licenses")
    # This is the first execution of any image-derived bytes, on the runner,
    # after registry credentials have been removed and all archive checks passed.
    actual_version = blender_version(root, profile)
    if actual_version != receipt["version_output"]:
        raise ValueError("actual Blender build receipt differs from carrier receipt")
    write_json(destination / "install-receipt.json", {"schema": 1,
               "manifest_ref": expected_ref, "archive_sha256": release["archive_sha256"],
               "licenses_sha256": receipt["licenses_sha256"], "version_output": actual_version})
    return root



def installation_route(event, head_repo, repository, ref):
    """Choose the route before requesting any registry credentials."""
    if not repository:
        raise ValueError("missing repository identity")
    if event == "pull_request":
        if not head_repo:
            raise ValueError("missing pull-request head repository identity")
        return "ghcr" if head_repo == repository else "official-fork"
    if event == "push" and ref == "refs/heads/main":
        return "ghcr"
    if event == "merge_group" and ref.startswith("refs/heads/gh-readonly-queue/main/"):
        return "ghcr"
    raise ValueError("unsupported acceptance event or branch")


def official_install(release_path, consumer_path, destination):
    # A preselected external-fork route, not a retry/fallback after registry failure.
    # Reuse the same official checksum/size, safe extraction and actual version gate.
    _, _, profile = locked_release(release_path, consumer_path)
    with contextlib.redirect_stdout(sys.stderr):
        prepare(release_path, consumer_path, destination)
    root = destination / "extracted" / profile.root
    if not (root / "blender").is_file() or not os.access(root / "blender", os.X_OK):
        raise ValueError("official install lacks verified executable")
    return root


def selected_root(route, ghcr_root, official_root):
    """Require exactly one successful output matching the preselected route."""
    if route == "ghcr" and ghcr_root and not official_root:
        root = Path(ghcr_root)
    elif route == "official-fork" and official_root and not ghcr_root:
        root = Path(official_root)
    else:
        raise ValueError("missing, duplicate or mismatched Blender installation route")
    if not root.is_absolute() or not (root / "blender").is_file() or not os.access(root / "blender", os.X_OK):
        raise ValueError("selected Blender installation lacks executable")
    return root


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    for name in ("ref", "install", "official-install"):
        p = sub.add_parser(name)
        p.add_argument("--release", type=Path, required=True)
        p.add_argument("--consumer", type=Path, required=True)
        if name == "install":
            p.add_argument("--carrier-directory", type=Path, required=True)
            p.add_argument("--pulled-ref", required=True)
            p.add_argument("--labels", type=Path, required=True)
        if name in ("install", "official-install"):
            p.add_argument("--out", type=Path, required=True)
    p = sub.add_parser("route")
    p.add_argument("--event", required=True)
    p.add_argument("--head-repo", required=True)
    p.add_argument("--repository", required=True)
    p.add_argument("--ref", required=True)
    p = sub.add_parser("selected-root")
    p.add_argument("--route", required=True)
    p.add_argument("--ghcr-root", required=True)
    p.add_argument("--official-root", required=True)
    args = parser.parse_args()
    if args.command == "ref":
        print(locked_ref(args.release, args.consumer))
    elif args.command == "official-install":
        print(official_install(args.release, args.consumer, args.out))
    elif args.command == "route":
        print(installation_route(args.event, args.head_repo, args.repository, args.ref))
    elif args.command == "selected-root":
        print(selected_root(args.route, args.ghcr_root, args.official_root))
    else:
        print(verify_and_extract(args.release, args.consumer, args.carrier_directory,
                                 args.pulled_ref, args.labels, args.out))


if __name__ == "__main__":
    main()
