"""Stage a Win64 Unreal editor plugin with an explicit ReachinStockings ABI DLL."""

import argparse
import shutil
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PLUGIN = Path(__file__).resolve().parent / "ReachinStockings"
ABI_HEADER = ROOT / "crates/reachin-ffi/include/reachin_ffi.h"
ASSET_V1 = ROOT / "validation/asset-v1"
CC0 = ROOT / "crates/reachin-body/assets/mannequins"


def stage(output, dll, with_qa):
    output, dll = output.resolve(), dll.resolve()
    if output == PLUGIN or PLUGIN in output.parents:
        raise ValueError("output must be outside the plugin source directory")
    if output.exists():
        raise FileExistsError(f"refusing to overwrite {output}")
    if dll.suffix.lower() != ".dll" or not dll.is_file():
        raise ValueError("provide the Win64 reachin_ffi.dll from this repository revision")
    with dll.open("rb") as fp:
        if fp.read(2) != b"MZ":
            raise ValueError("the supplied core library is not a Windows PE file")

    records = [
        (PLUGIN / "ReachinStockings.uplugin", "ReachinStockings.uplugin"),
        (PLUGIN / "Config/FilterPlugin.ini", "Config/FilterPlugin.ini"),
        (ABI_HEADER, "ThirdParty/Reachin/include/reachin_ffi.h"),
        (dll, "Binaries/ThirdParty/Reachin/Win64/reachin_ffi.dll"),
        (ASSET_V1 / "black.rsk.json", "Resources/black.rsk.json"),
        (CC0 / "LICENSE_CC0.txt", "Resources/LICENSE_CC0.txt"),
    ]
    for source in sorted((PLUGIN / "Source").rglob("*")):
        if source.is_file() and source.suffix in {".cpp", ".h", ".cs"}:
            records.append((source, source.relative_to(PLUGIN)))
    if with_qa:
        records.extend([
            (ASSET_V1 / "expected.json", "Resources/qa/asset-v1-expected.json"),
            (CC0 / "cc0_female_lower.obj", "Resources/qa/cc0_female_lower.obj"),
        ])
    for source, _ in records:
        if not source.is_file():
            raise FileNotFoundError(source)

    output.mkdir(parents=True, exist_ok=False)
    for source, relative in records:
        target = output / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, target)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dll", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--with-qa", action="store_true", help="include public frozen QA fixtures")
    args = parser.parse_args()
    try:
        stage(args.out, args.dll, args.with_qa)
    except (OSError, ValueError) as error:
        parser.exit(2, f"ReachinStockings staging failed: {error}\n")
    print(f"Staged ReachinStockings: {args.out}")


if __name__ == "__main__":
    main()
