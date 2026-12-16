#!/usr/bin/env python3
"""Unit tests for tools/indexer/query-vest-events.py (run with `python3 -m unittest`)."""
import base64
import hashlib
import importlib.util
import os
import struct
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
SPEC = importlib.util.spec_from_file_location(
    "query_vest_events",
    os.path.join(HERE, "query-vest-events.py"),
)
KIT = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(KIT)


class QueryVestEventsTests(unittest.TestCase):
    def test_selectors_cover_all_eleven_events(self):
        expected = {
            "Created": "ff55b26d55f2793a",
            "Claimed": "aa25b4641ce8cb29",
            "Cancelled": "fee82a2f47263d1f",
            "MilestoneSignalled": "0882439381b3eec9",
            "BeneficiaryTransferred": "3edd69d43332bdb2",
            "MadeIrrevocable": "b1ee48fe41415029",
            "FloatToppedUp": "ace921d650f07cfe",
            "FloatWithdrawn": "935719c82b800577",
            "FloatDrawn": "4e0342583ed00ce2",
            "FloatRefunded": "74ca136cae293329",
            "ConfigInitialized": "f0002943e0d4f65e",
        }
        self.assertEqual(len(KIT.SELECTORS), 11)
        for name, selector in expected.items():
            computed = hashlib.sha256(f"vesting::{name}".encode()).hexdigest()[:16]
            self.assertEqual(computed, selector)
            self.assertEqual(KIT.SELECTORS[selector], name)
        self.assertEqual(KIT.CONFIG_INITIALIZED_SELECTOR, "f0002943e0d4f65e")

    def test_decode_float_events_6_through_9_and_unknown_tag(self):
        sched_bytes = bytes([0x11]) * 32
        payer_bytes = bytes([0x22]) * 32
        creator_bytes = bytes([0x33]) * 32
        bene_bytes = bytes([0x44]) * 32
        at_ms = 1797187235926

        # Tag 6: FloatToppedUp (no `at` field — 32 + 1 + 32 + 16 + 16 = 97 bytes).
        top_up_payload = (
            sched_bytes
            + struct.pack("<B", 6)
            + payer_bytes
            + (500).to_bytes(16, "little")
            + (1500).to_bytes(16, "little")
        )
        self.assertEqual(len(top_up_payload), 97)
        ev6 = {
            "program_account_id": KIT.VEST,
            "selector": "ace921d650f07cfe",
            "data": base64.b64encode(top_up_payload).decode("ascii"),
        }
        d6 = KIT.show(ev6)
        self.assertEqual(d6["kind"], "FloatToppedUp")
        self.assertEqual(d6["schedule"], KIT.b58(sched_bytes))
        self.assertEqual(d6["payer"], KIT.b58(payer_bytes))
        self.assertEqual(d6["amount"], 500)
        self.assertEqual(d6["float_total"], 1500)
        self.assertNotIn("at", d6)
        self.assertNotIn("trailing_bytes", d6)
        self.assertNotIn("selector_mismatch", d6)

        # Tag 7: FloatWithdrawn (32 + 1 + 32 + 16 + 8 = 89 bytes).
        withdraw_payload = (
            sched_bytes
            + struct.pack("<B", 7)
            + creator_bytes
            + (650).to_bytes(16, "little")
            + struct.pack("<Q", at_ms)
        )
        self.assertEqual(len(withdraw_payload), 89)
        ev7 = {
            "program_account_id": KIT.VEST,
            "selector": "935719c82b800577",
            "data": base64.b64encode(withdraw_payload).decode("ascii"),
        }
        d7 = KIT.show(ev7)
        self.assertEqual(d7["kind"], "FloatWithdrawn")
        self.assertEqual(d7["recipient"], KIT.b58(creator_bytes))
        self.assertEqual(d7["amount"], 650)
        self.assertEqual(d7["at"], "2026-12-13 18:40:35Z")
        self.assertNotIn("trailing_bytes", d7)
        self.assertNotIn("selector_mismatch", d7)

        # Tag 8: FloatDrawn (32 + 1 + 32 + 16 + 16 + 8 = 105 bytes).
        drawn_payload = (
            sched_bytes
            + struct.pack("<B", 8)
            + bene_bytes
            + (300).to_bytes(16, "little")
            + (700).to_bytes(16, "little")
            + struct.pack("<Q", at_ms)
        )
        self.assertEqual(len(drawn_payload), 105)
        ev8 = {
            "program_account_id": KIT.VEST,
            "selector": "4e0342583ed00ce2",
            "data": base64.b64encode(drawn_payload).decode("ascii"),
        }
        d8 = KIT.show(ev8)
        self.assertEqual(d8["kind"], "FloatDrawn")
        self.assertEqual(d8["recipient"], KIT.b58(bene_bytes))
        self.assertEqual(d8["amount"], 300)
        self.assertEqual(d8["float_remaining"], 700)
        self.assertEqual(d8["at"], "2026-12-13 18:40:35Z")
        self.assertNotIn("trailing_bytes", d8)
        self.assertNotIn("selector_mismatch", d8)

        # Tag 9: FloatRefunded (32 + 1 + 32 + 16 + 8 = 89 bytes).
        refund_payload = (
            sched_bytes
            + struct.pack("<B", 9)
            + creator_bytes
            + (400).to_bytes(16, "little")
            + struct.pack("<Q", at_ms)
        )
        self.assertEqual(len(refund_payload), 89)
        ev9 = {
            "program_account_id": KIT.VEST,
            "selector": "74ca136cae293329",
            "data": base64.b64encode(refund_payload).decode("ascii"),
        }
        d9 = KIT.show(ev9)
        self.assertEqual(d9["kind"], "FloatRefunded")
        self.assertEqual(d9["recipient"], KIT.b58(creator_bytes))
        self.assertEqual(d9["amount"], 400)
        self.assertEqual(d9["at"], "2026-12-13 18:40:35Z")
        self.assertNotIn("trailing_bytes", d9)
        self.assertNotIn("selector_mismatch", d9)

        # Unknown future tag (e.g. 99 with arbitrary non-timestamp bytes): skips tail safely.
        unknown_payload = sched_bytes + struct.pack("<B", 99) + b"\xff" * 17
        d_unk = KIT.decode(unknown_payload)
        self.assertEqual(d_unk["kind"], "?99")
        self.assertEqual(d_unk["schedule"], KIT.b58(sched_bytes))
        self.assertEqual(d_unk["unknown_bytes"], 17)
        self.assertNotIn("at", d_unk)
        self.assertNotIn("trailing_bytes", d_unk)

    def test_decode_config_initialized_by_selector(self):
        # Exact Ag79c ConfigInitialized addresses from docs/live/events-ag79c-20261214.md (block 12614).
        config_addr = "3AZ2rjYYJrazVFktQusheaBXHs4k9XwkBfsPHJrABds1"
        token_prog = "FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y"
        payload = KIT.b58dec(config_addr) + KIT.b58dec(token_prog)
        self.assertEqual(len(payload), 64)

        decoded = KIT.decode(payload, selector=KIT.CONFIG_INITIALIZED_SELECTOR)
        self.assertEqual(
            decoded,
            {
                "kind": "ConfigInitialized",
                "config": config_addr,
                "token_program": token_prog,
            },
        )
        self.assertNotIn("trailing_bytes", decoded)

        ev = {
            "program_account_id": KIT.VEST,
            "selector": KIT.CONFIG_INITIALIZED_SELECTOR,
            "data": base64.b64encode(payload).decode("ascii"),
        }
        shown = KIT.show(ev)
        self.assertEqual(shown, decoded)
        self.assertNotIn("selector_mismatch", shown)

        # Extra trailing bytes are flagged cleanly.
        with_trailing = KIT.decode(payload + b"\x99", selector=KIT.CONFIG_INITIALIZED_SELECTOR)
        self.assertEqual(with_trailing["trailing_bytes"], 1)

    def test_decode_live_beneficiary_transferred_event(self):
        # Raw base64 payload from docs/live/events-ag79c-20261214.md (block 16198, tx 71d9e185...).
        ev = {
            "program_account_id": KIT.VEST,
            "selector": "3edd69d43332bdb2",
            "data": (
                "hJsJnNk1LLPeNHlPuVLwGneQoXZSKONPOhgI7CWmMIEEpYfzV9tISfSDNw7XSQyy"
                "ClR9366wWrjjiYra4nS7zwbjL4JGXukL8+2Nk2ow5L/wFVnRgNTILrV9FEcmt2Htn"
                "FbwtHCiAQAA"
            ),
        }
        decoded = KIT.show(ev)
        self.assertEqual(decoded["kind"], "BeneficiaryTransferred")
        self.assertEqual(decoded["old"], "C9AWKV37TC5Nq9LJp961Yv31qY6qBxhyZQsbutsa7aQm")
        self.assertEqual(decoded["at"], "2026-12-13 18:40:35Z")
        self.assertTrue(decoded["schedule"].startswith("9vdw4akd"))
        self.assertTrue(decoded["schedule"].endswith("4zeL"))
        self.assertTrue(decoded["new"].startswith("GHqZjx6e"))
        self.assertTrue(decoded["new"].endswith("HDSs"))
        self.assertNotIn("trailing_bytes", decoded)
        self.assertNotIn("selector_mismatch", decoded)

    def test_decode_claimed_and_backwards_compatible_one_arg_call(self):
        sched_bytes = bytes([0x11]) * 32
        amount = 500
        to_private = 1
        claimed_total = 1000
        at_ms = 1797187235926
        payload = (
            sched_bytes
            + struct.pack("<B", 1)  # Claimed tag
            + amount.to_bytes(16, "little")
            + struct.pack("<B", to_private)
            + claimed_total.to_bytes(16, "little")
            + struct.pack("<Q", at_ms)
        )
        # verify-events.py calls kit.decode(data) with a single positional argument.
        decoded = KIT.decode(payload)
        self.assertEqual(decoded["kind"], "Claimed")
        self.assertEqual(decoded["schedule"], KIT.b58(sched_bytes))
        self.assertEqual(decoded["amount"], 500)
        self.assertTrue(decoded["to_private"])
        self.assertEqual(decoded["claimed_total"], 1000)
        self.assertEqual(decoded["at"], "2026-12-13 18:40:35Z")
        self.assertNotIn("trailing_bytes", decoded)

    def test_parse_tx_row_supports_legacy_and_ag79c_formats_and_defaults(self):
        legacy = KIT.parse_tx_row("claim-public\t7776\t9d83a800\tClaimed 136176\n")
        self.assertEqual(legacy["format"], "legacy")
        self.assertEqual(legacy["block"], 7776)
        self.assertEqual(legacy["kind"], "Claimed")

        ag79c = KIT.parse_tx_row(
            "app_private_claim_585\t0\t318fcf…7e8b\tClaimed\t1\tamount=585,to_private=1\n"
        )
        self.assertEqual(ag79c["format"], "ag79c")
        self.assertEqual(ag79c["block"], 0)
        self.assertEqual(ag79c["kind"], "Claimed")
        self.assertEqual(ag79c["count"], 1)
        self.assertEqual(ag79c["checks"], "amount=585,to_private=1")

        args = KIT.parse_args([])
        self.assertEqual(args.program, "Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE")
        self.assertEqual(
            [os.path.basename(p) for p in args.tx_lists],
            ["txs-ag79c-20261213.tsv", "txs-ag79c-20261214.tsv"],
        )


if __name__ == "__main__":
    unittest.main()
