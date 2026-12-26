import csv
from decimal import Decimal
from pathlib import Path
import tempfile
import unittest
from check_yarn_compression_cycle import FIELDS, compare

REFERENCE = Path(__file__).resolve().parents[1] / "validation/yarn-compression-v1/cycle.csv"


class CompressionCycleControls(unittest.TestCase):
    def setUp(self):
        self.root = tempfile.TemporaryDirectory()
        self.addCleanup(self.root.cleanup)
        self.actual = Path(self.root.name) / "cycle.csv"
        with REFERENCE.open(encoding="utf-8", newline="") as stream:
            self.rows = list(csv.DictReader(stream))

    def save(self):
        with self.actual.open("w", encoding="utf-8", newline="") as stream:
            writer = csv.DictWriter(stream, FIELDS)
            writer.writeheader()
            writer.writerows(self.rows)

    def test_exact_and_one_equal_atom(self):
        self.save()
        self.assertTrue(all(v == 0 for v in compare(REFERENCE, self.actual).values()))
        row = self.rows[0]
        # One equally weighted cover atom's visibility sample, rounded as CSV.
        delta = Decimal(1) / (int(row["F"]) * 4096)
        row["cover_joint"] = f"{Decimal(row['cover_joint']) + delta:.8f}"
        self.save()
        self.assertGreater(compare(REFERENCE, self.actual)["cover_joint"], 0)

    def test_two_atoms_or_core_change_rejected(self):
        row = self.rows[0]
        old = row["cover_joint"]
        row["cover_joint"] = f"{Decimal(old) + Decimal(2)/(int(row['F'])*4096):.8f}"
        self.save()
        with self.assertRaisesRegex(ValueError, "cover_joint"):
            compare(REFERENCE, self.actual)
        row["cover_joint"] = old
        row["core_joint"] = f"{Decimal(row['core_joint']) + Decimal('1e-8'):.8f}"
        self.save()
        with self.assertRaisesRegex(ValueError, "core_joint"):
            compare(REFERENCE, self.actual)

    def test_numeric_and_nonfinite_rejected(self):
        row = self.rows[0]
        row["ratio"] = f"{Decimal(row['ratio']) + Decimal('2e-8'):.8f}"
        self.save()
        with self.assertRaisesRegex(ValueError, "ratio"):
            compare(REFERENCE, self.actual)
        row["ratio"] = "NaN"
        self.save()
        with self.assertRaisesRegex(ValueError, "nonfinite"):
            compare(REFERENCE, self.actual)

    def test_missing_and_duplicate_keys_rejected(self):
        first = self.rows.pop(0)
        self.save()
        with self.assertRaisesRegex(ValueError, "84 unique"):
            compare(REFERENCE, self.actual)
        self.rows.append(self.rows[0].copy())
        self.save()
        with self.assertRaisesRegex(ValueError, "duplicate"):
            compare(REFERENCE, self.actual)
        self.rows[-1] = first
        self.save()
        self.assertEqual(compare(REFERENCE, self.actual)["ratio"], 0)
