import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))
from reset_credits import claude_grants, codex_grants, inventory_status


class ResetInventoryTests(unittest.TestCase):
    def test_claude_counts_saved_grants_even_when_not_usable_yet(self):
        data = {"cedar_ember": {"eligible": True, "grants": [
            {"resets_left": 2, "starts_at": 50, "ends_at": 200, "usable_now": False},
            {"resets_left": 1, "ends_at": 90},
            {"resets_left": 1, "ends_at": 300, "paused": True},
            {"resets_left": 1, "starts_at": 150, "ends_at": 300},
        ]}}
        self.assertEqual(claude_grants(data, 100), [{"count": 2, "expires_at": 200}])

    def test_codex_uses_authoritative_count_when_details_are_partial(self):
        data = {"available_count": 3, "credits": [
            {"status": "available", "expires_at": 200},
            {"status": "redeemed", "expires_at": 300},
        ]}
        self.assertEqual(codex_grants(data, 100), [
            {"count": 1, "expires_at": 200}, {"count": 2, "expires_at": None}])

    def test_expired_grants_drop_without_waiting_for_a_network_refresh(self):
        data = {"observed_at": 100, "grants": [
            {"count": 1, "expires_at": 150}, {"count": 2, "expires_at": 300}]}
        self.assertEqual(inventory_status(data, 149), (3, 150))
        self.assertEqual(inventory_status(data, 150), (2, 300))
        self.assertIsNone(inventory_status(data, 701))

    def test_absent_or_malformed_inventory_is_unknown(self):
        self.assertIsNone(inventory_status(None, 100))
        self.assertIsNone(inventory_status({"observed_at": 100, "grants": [
            {"count": True, "expires_at": None}]}, 100))
        with self.assertRaises(ValueError):
            claude_grants({"cedar_ember": None}, 100)
