#!/usr/bin/env python3
"""Renders qml/Main.qml to PNG files without Basecamp, with a stand-in for the vesting module.

Usage: render.py <qml binary> <output dir> [scenario ...]
Needs QML_IMPORT_PATH (Qt 6 QML modules plus Logos.Theme) and QT_PLUGIN_PATH set, and
QT_QPA_PLATFORM=offscreen to run without a display. The stand-in answers the module's calls with
the shapes vesting-module-core gives (see miniapp/module/core/src/lib.rs); a scenario then
presses through the view. Any QML error is printed under the scenario's name.
"""
import json, os, subprocess, sys, tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ME = "11" * 32
PRIV = "22" * 32
OTHER = "33" * 32
NOW = 1795200000000
DAY = 86400000


def lez(units):
    whole, frac = divmod(int(units), 10**9)
    text = f"{whole:,}" + ("." + f"{frac:09d}".rstrip("0") if frac else "")
    return text + " LEZ"


def schedule(id, kind, total, claimed, claimable, mine, **extra):
    locked = str(int(total) - int(claimed) - int(claimable))
    row = {"id": id, "kind": kind, "creator": ME, "beneficiary": ME, "token": "00" * 32, "total": total,
           "total_display": lez(total), "claimed": claimed, "claimed_display": lez(claimed),
           "claimable": claimable, "claimable_display": lez(claimable), "locked": locked, "locked_display": lez(locked),
           "signalled": [], "cancelable": True, "transferable": True, "cancel_authority": ME, "milestone_authority": ME,
           "cancelled": False, "address": "44" * 32, "mine": mine}
    row.update(extra)
    return row


LIST = {"ok": True, "time": NOW, "names": {ME: "alice"}, "schedules": [
    schedule(0, {"type": "linear", "start": NOW - 30 * DAY, "end": NOW + 330 * DAY}, "1000000", "52000", "31333",
             {"beneficiary": True, "creator": True, "cancel_authority": True, "milestone_authority": True}),
    schedule(1, {"type": "milestone", "tranches": ["400000", "600000"]}, "1000000", "0", "400000",
             {"beneficiary": False, "creator": True, "cancel_authority": True, "milestone_authority": True},
             beneficiary=OTHER, signalled=[True, False]),
]}
with open(os.path.join(HERE, "..", "module", "core", "network", "lez-testnet.json"), encoding="utf-8") as _f:
    PROFILE = json.load(_f)
# A program entry is an id, or an object with its id (and, for Vest, its floor block).
PROFILE_PROGRAMS = {k: (v.get("id") if isinstance(v, dict) else v) for k, v in PROFILE.get("programs", {}).items()}
SAMPLE_PROGRAM = PROFILE_PROGRAMS.get("vesting") or "11111111111111111111111111111111"

SETTINGS = {"ok": True, "connected": True, "status": "ready", "chain": True, "has_password": False, "data_dir": "~/Library/Application Support/Logos/vesting",
            "settings": {"network_file": "", "rpc": "", "chain_id": "", "zone_id": "", "program": "", "token_program": "", "lns_registry": "", "clock_elf": ""},
            "network": {"name": PROFILE.get("name", "lez-testnet"), "source": "built-in",
                        "lez_version": PROFILE.get("lez_version", "0.4.1"),
                        "rpc": PROFILE.get("rpc", ""),
                        "chain_id": PROFILE.get("channel_id", ""),
                        "zone_id": PROFILE.get("zone_id", ""),
                        "program": PROFILE_PROGRAMS.get("vesting") or None,
                        "token_program": PROFILE_PROGRAMS.get("token") or None,
                        "lns_registry": PROFILE_PROGRAMS.get("registry") or None,
                        # As the module's settings answer them: the profile's earlier deployments.
                        "earlier": [{"program": e.get("id"), "token_program": e.get("token"), "floor_block": e.get("floor_block")}
                                    for e in PROFILE.get("programs", {}).get("vesting_legacy", [])]}}
ACCOUNTS = {"ok": True, "accounts": [
    {"id": ME, "base58": "2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD", "private": False, "balance": "28431410", "balance_display": "0.02843141 LEZ", "name": "alice"},
    {"id": PRIV, "base58": "3DyBfLzS7f9yJeKHsQ2FoLxNbyAvKMq4QEo1WdLm8vZR", "private": True, "balance": "0", "balance_display": "0 LEZ", "name": None}]}


CANCELLED = {"ok": True, "time": NOW, "names": {ME: "alice"}, "schedules": [
    schedule(0, {"type": "linear", "start": NOW - 2 * DAY, "end": NOW + DAY}, "1000000", "652652", "231",
             {"beneficiary": True, "creator": True, "cancel_authority": True, "milestone_authority": True},
             cancelled=True, cancelled_at=NOW - 3600000, vested_at_cancel="652883", refund="347117", refund_display=lez("347117"),
             locked="347117", locked_display=lez("347117"))]}
CLAIMED = {"ok": True, "time": NOW, "names": {ME: "alice"}, "schedules": [
    schedule(0, {"type": "linear", "start": NOW - 9 * DAY, "end": NOW - DAY}, "1000000", "1000000", "0",
             {"beneficiary": True, "creator": True, "cancel_authority": True, "milestone_authority": True})]}
FIRST = dict(SETTINGS, connected=False, status="not opened yet", signer="names")
READONLY_SETTINGS = dict(SETTINGS, connected=True, status="ready", signer="names", wallet_open=False, wallet_locked=False)
NAMES_SETTINGS = dict(SETTINGS, signer="names", wallet_open=False, wallet_locked=False)
# Saved wallet folder after restart (no password in memory): locked, not an error, chain still readable.
WALLET_LOCKED = dict(SETTINGS, connected=True, status="wallet locked", signer="wallet", wallet_open=False, wallet_locked=True,
                     settings=dict(SETTINGS["settings"], wallet_dir="~/.lee/wallet"))
# Opened wallet folder ready to sign directly with Vest's own confirmation sheets.
WALLET_OPEN = dict(SETTINGS, connected=True, status="ready", signer="wallet", wallet_open=True, wallet_locked=False,
                   settings=dict(SETTINGS["settings"], wallet_dir="~/.lee/wallet"))
OLD_WALLET = WALLET_LOCKED
WALLET_DISCLOSURE = (
    "Privacy disclosure — claim to a private account\n"
    f"Claiming {lez('31333')} from schedule 0.\n"
    f"Visible on-chain: the claim amount ({lez('31333')}), the beneficiary address (alice), and the vesting schedule address.\n"
    "The fee is paid in public from alice.\n"
    "Not traceable: the destination private account (Private/3DyBfLzS7f9yJeKHsQ2FoLxNbyAvKMq4QEo1WdLm8vZR) and any subsequent movements of the claimed tokens.\n"
    "A one-time address receives it; only your wallet can link it to your account."
)
WALLET_PUBLIC_SUMMARY = {"ok": True, "summary": {
    "schedule": 0, "claimable": "31333", "claimable_display": lez("31333"),
    "is_token": False, "token_name": None, "beneficiary": ME,
    "beneficiary_base58": "2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD",
    "destination": "Public/2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD",
    "estimated_fee": "466192", "estimated_fee_display": lez("466192"),
    "fee_simulated": True, "fee_payer": "caller",
    "fee_reserve": "512000", "fee_reserve_display": lez("512000"),
    "fee_needed": "512000", "fee_needed_display": lez("512000"),
    "fee_available": "28431410", "fee_available_display": lez("28431410"),
    "short_by": "0", "short_by_display": lez("0"),
    "fee_covered": True, "revert_reason": None, "next_unlock": None,
    "destination_kind": "public", "disclosure": None
}}
WALLET_PRIVATE_COVERED = {"ok": True, "summary": {
    "schedule": 0, "claimable": "31333", "claimable_display": lez("31333"),
    "is_token": False, "token_name": None, "beneficiary": ME,
    "beneficiary_base58": "2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD",
    "destination": "Private/3DyBfLzS7f9yJeKHsQ2FoLxNbyAvKMq4QEo1WdLm8vZR",
    "estimated_fee": "5559408", "estimated_fee_display": lez("5559408"),
    "fee_simulated": True, "fee_payer": "caller",
    "fee_reserve": "5657976", "fee_reserve_display": lez("5657976"),
    "fee_needed": "5657976", "fee_needed_display": lez("5657976"),
    "fee_available": "28431410", "fee_available_display": lez("28431410"),
    "short_by": "0", "short_by_display": lez("0"),
    "fee_covered": True, "revert_reason": None, "next_unlock": None,
    "destination_kind": "private", "disclosure": WALLET_DISCLOSURE
}}
WALLET_PRIVATE_SHORT = {"ok": True, "summary": {
    "schedule": 0, "claimable": "31333", "claimable_display": lez("31333"),
    "is_token": False, "token_name": None, "beneficiary": ME,
    "beneficiary_base58": "2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD",
    "destination": "Private/3DyBfLzS7f9yJeKHsQ2FoLxNbyAvKMq4QEo1WdLm8vZR",
    "estimated_fee": "5559408", "estimated_fee_display": lez("5559408"),
    "fee_simulated": True, "fee_payer": "caller",
    "fee_reserve": "5657976", "fee_reserve_display": lez("5657976"),
    "fee_needed": "5657976", "fee_needed_display": lez("5657976"),
    "fee_available": "2000000", "fee_available_display": lez("2000000"),
    "short_by": "3657976", "short_by_display": lez("3657976"),
    "fee_covered": False, "revert_reason": None, "next_unlock": None,
    "destination_kind": "private", "disclosure": WALLET_DISCLOSURE
}}
CHAIN = SETTINGS["network"]["chain_id"]
CONFIG = {"zone": {"id": "home", "channel": CHAIN, "home": True}, "features": ["request_access_with"]}
GRANTED = {"connected": True, "accounts": [{"account": "Public/2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD", "account_kind": "public"}]}
NOT_GRANTED = {"connected": False, "accounts": []}
WALLET_ON = {"get_config": dict(CONFIG, features=["call_reads_clock"]), "granted_accounts": GRANTED, "account_balances": []}
DONE_GUIDE = dict(NAMES_SETTINGS, settings=dict(SETTINGS["settings"], guide_done=["2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD"]))
NAMES_ROW = {"name": "names", "moduleName": "names", "type": "core", "category": "wallet", "displayName": "Names", "version": "0.19.0"}
CLAIM_CALL = {"ok": True, "program": SAMPLE_PROGRAM, "accounts_json": "[]", "instruction_hex": "05",
              "amount": "31333", "amount_display": lez("31333"), "summary": "Claim", "caller": "Public/2BhK"}

# Schedules arriving by themselves: two to claim (one from bob), one still unvested, one finished.
BOB = "55" * 32
INCOMING = {"ok": True, "time": NOW, "names": {ME: "alice", BOB: "bob"}, "schedules": [
    schedule(0, {"type": "linear", "start": NOW - 30 * DAY, "end": NOW + 330 * DAY}, "1000000", "52000", "31333",
             {"beneficiary": True, "creator": True, "cancel_authority": True, "milestone_authority": True}),
    schedule(2, {"type": "cliff-linear", "start": NOW - 60 * DAY, "cliff": NOW - DAY, "end": NOW + 300 * DAY}, "5000000000000", "0", "833333333333",
             {"beneficiary": True, "creator": False, "cancel_authority": False, "milestone_authority": False}, creator=BOB, cancel_authority=BOB, milestone_authority=BOB),
    schedule(3, {"type": "linear", "start": NOW + 9 * DAY, "end": NOW + 374 * DAY}, "12000000000000", "0", "0",
             {"beneficiary": True, "creator": False, "cancel_authority": False, "milestone_authority": False}, creator=BOB, cancel_authority=BOB, milestone_authority=BOB,
             next_unlock=NOW + 9 * DAY + 1, address="66" * 32),
    schedule(4, {"type": "linear", "start": NOW - 90 * DAY, "end": NOW - 10 * DAY}, "250000000000", "250000000000", "0",
             {"beneficiary": True, "creator": False, "cancel_authority": False, "milestone_authority": False}, creator=BOB, cancel_authority=BOB, milestone_authority=BOB),
    schedule(1, {"type": "milestone", "tranches": ["400000", "600000"]}, "1000000", "0", "400000",
             {"beneficiary": False, "creator": True, "cancel_authority": True, "milestone_authority": True},
             beneficiary=OTHER, signalled=[True, False]),
]}
SCAN_DONE = {"ok": True, "chain_id": SETTINGS["network"]["chain_id"], "from_block": 45884, "to_block": 45883, "tip": 45883, "done": True, "found": [], "new": [], "incoming": 4, "known": 20, "pending": 0}
SCAN_NEW = dict(SCAN_DONE, found=["7Ue2Wx…"], new=[{"id": 3, "address": "66" * 32, "creator": BOB}])
# Two deployments: the current Vest's schedule 0 and the earlier deployment's own 0
# (id 1000000000, a VESTTEST token schedule on its own token program), in one list.
EARLIER = {"ok": True, "time": NOW, "names": {ME: "alice", BOB: "bob"}, "schedules": [
    schedule(0, {"type": "linear", "start": NOW - 30 * DAY, "end": NOW + 330 * DAY}, "1000000", "52000", "31333",
             {"beneficiary": True, "creator": True, "cancel_authority": True, "milestone_authority": True},
             program="Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE", token_program="FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y", earlier=False),
    schedule(1000000000, {"type": "linear", "start": NOW - 60 * DAY, "end": NOW + 300 * DAY}, "1000", "0", "166",
             {"beneficiary": True, "creator": False, "cancel_authority": False, "milestone_authority": False}, creator=BOB, cancel_authority=BOB, milestone_authority=BOB,
             number=0, earlier=True, program="H4BEP7pMFjS2tiZmPfRgjfYUeMkC8A3U5VmFRs8UeDN", token_program="DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD",
             token="62" * 32, token_base58="7nKjuSe9zRbBbLZhkDzUKBoG2MCs7VTmTygiPPu46SSW", token_name="VESTTEST",
             total_display="1,000 VESTTEST", claimed_display="0 VESTTEST", claimable_display="166 VESTTEST", locked_display="834 VESTTEST", address="77" * 32),
]}

# Vest 0.10.3 (vt3): a TKNA schedule (18 decimals) as the module 0.9.2 sends it: whole TKNA with
# the symbol, `symbol` and `decimals` on the row; and the payer's TKNA holding for Create.
E18 = 10 ** 18
TKNA_B58 = "HmECYnR1VwgxM61FcoFPvx2JCF9MDx9jmYKapVx1VGb"
TKNA_HEX = "044b4d1cae0af8fc3ab2adf709be6159f40e01bd2ebb04ffd6befb509fc537a8"
TKNA_LIST = {"ok": True, "time": NOW, "names": {ME: "alice", BOB: "bob"}, "schedules": [
    schedule(2, {"type": "linear", "start": NOW - 60 * DAY, "end": NOW + 300 * DAY}, str(100 * E18), "0", str(16666666666666666666),
             {"beneficiary": True, "creator": False, "cancel_authority": False, "milestone_authority": False}, creator=BOB, cancel_authority=BOB, milestone_authority=BOB,
             program="Ag79cViDXWm9GaSeWF5CnRMjpMTVSwrdVpWzSCSYz4WE", token_program="FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y",
             token=TKNA_HEX, token_base58=TKNA_B58, token_name="TKNA", symbol="TKNA", decimals=18, is_token=True,
             total_display="100 TKNA", claimed_display="0 TKNA", claimable_display="16.666666666666666666 TKNA",
             locked=str(100 * E18 - 16666666666666666666), locked_display="83.333333333333333334 TKNA", address="78" * 32),
]}
TKNA_HOLDINGS = {"ok": True, "token_program": "FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y", "holdings": [
    {"account": ME, "account_base58": "2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD", "definition": TKNA_B58, "definition_hex": TKNA_HEX,
     "name": "Token A", "symbol": "TKNA", "decimals": 18, "balance": str(250 * E18), "balance_display": "250 TKNA", "total_supply": None}]}

# The app calls discover again until it is done: three answers not done, then the one that finds
# a schedule. Only the fourth answer names bob, so the line shows only if the loop went on.
SCAN_LOOP = [dict(SCAN_DONE, done=False, to_block=b, from_block=b - 1999) for b in (40699, 42699, 44699)] + [SCAN_NEW]

# A small LEZ schedule: 161 to claim, 25,000 in all, against a fee of 473,368 (amounts as 0 decimals).
SMALL_LIST = {"ok": True, "time": NOW, "names": {ME: "alice"}, "schedules": [
    schedule(0, {"type": "linear", "start": NOW - 2 * DAY, "end": NOW + 300 * DAY}, "25000", "0", "161",
             {"beneficiary": True, "creator": True, "cancel_authority": True, "milestone_authority": True},
             total_display="25,000 LEZ", claimed_display="0 LEZ", claimable_display="161 LEZ", locked_display="24,839 LEZ")]}
# Names Wallet with ME itself shared (ME's own base58), so the claim sheet opens under the schedule.
ME_B58 = "29d2S7vB453rNYFdR5Ycwt7y9haRT5fwVwL9zTmBhfV2"
ME_GUIDE = dict(NAMES_SETTINGS, settings=dict(SETTINGS["settings"], guide_done=[ME_B58]))
ME_ON = dict(WALLET_ON, granted_accounts={"connected": True, "accounts": [{"account": "Public/" + ME_B58, "account_kind": "public"}]})
ME_ACCOUNTS = {"ok": True, "accounts": [dict(ACCOUNTS["accounts"][0], base58=ME_B58, balance="29263768", balance_display="29,263,768 LEZ")]}
# Whole LEZ, as the testnet has it (settings carry the profile's native decimals and Vest's id).
ME_LEZ = dict(ME_GUIDE, network=dict(ME_GUIDE["network"], native_decimals=0))
SMALL_CALL = dict(CLAIM_CALL, amount="161", amount_display="161 LEZ")


def small_summary(claimable):
    return {"ok": True, "summary": dict(WALLET_PUBLIC_SUMMARY["summary"], claimable=claimable, claimable_display=f"{int(claimable):,} LEZ",
            estimated_fee="473368", estimated_fee_display="473,368 LEZ", fee_reserve="590344", fee_reserve_display="590,344 LEZ",
            fee_needed="590344", fee_needed_display="590,344 LEZ", fee_available="29263768", fee_available_display="29,263,768 LEZ")}


# Vest 0.11.5 (journey fixes): a request Names Wallet already sent, one still open, and two of the
# person's own schedules (for a claim open on the other one).
SENT_TX = "b9502e88122132bf50b636dfa600e2c27894efec080379b65c0ffae7e22e4d19"
TWO_LIST = {"ok": True, "time": NOW, "names": {ME: "alice"}, "schedules": [
    SMALL_LIST["schedules"][0],
    schedule(1, {"type": "linear", "start": NOW - 9 * DAY, "end": NOW + 30 * DAY}, "1000", "0", "230",
             {"beneficiary": True, "creator": True, "cancel_authority": True, "milestone_authority": True},
             address="45" * 32, total_display="1,000 LEZ", claimed_display="0 LEZ", claimable_display="230 LEZ", locked_display="770 LEZ")]}


# Each scenario: (vesting answers, names answers, script[, late script]). The late script runs
# after the app's first reads and its first scan have answered. Names answers are values (wrapped
# in the Provider SDK's envelope by the bridge).
SCENARIOS = {
    "first-run": ({"settings": FIRST}, {"get_config": CONFIG, "granted_accounts": NOT_GRANTED}, ""),
    "connect-pending": ({"settings": FIRST}, {"get_config": CONFIG, "granted_accounts": NOT_GRANTED,
                        "request_access": {"request": "ab" * 16, "kind": "connect", "state": "pending"}, "request_status": {"request": "ab" * 16, "kind": "connect", "state": "pending"}}, "root.connectNames()"),
    "names-missing": ({"settings": FIRST}, {"__missing": True}, ""),
    "other-zone": ({"settings": FIRST}, {"get_config": {"zone": {"id": "home", "channel": "01" * 32, "home": True}}}, ""),
    "guide-receive": ({"settings": NAMES_SETTINGS}, {"get_config": CONFIG, "granted_accounts": GRANTED, "account_balances": []}, ""),
    "guide-pay": ({"settings": NAMES_SETTINGS}, {"get_config": CONFIG, "granted_accounts": GRANTED, "account_balances": []}, "root.guideRole = 'pay'"),
    "recipient-empty": ({"settings": NAMES_SETTINGS, "list": {"ok": True, "time": NOW, "names": {}, "schedules": []}},
                        {"get_config": CONFIG, "granted_accounts": GRANTED, "account_balances": []}, "root.guideOpen = false; root.finishGuide()"),
    "recipient": ({"settings": dict(NAMES_SETTINGS, settings=dict(SETTINGS["settings"], guide_done=["2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD"]))},
                  {"get_config": CONFIG, "granted_accounts": GRANTED, "account_balances": []}, ""),
    "claim-confirm": ({"settings": dict(NAMES_SETTINGS, settings=dict(SETTINGS["settings"], guide_done=["2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD"])), "claim_call": CLAIM_CALL},
                      {"get_config": CONFIG, "granted_accounts": GRANTED, "account_balances": []}, "root.beginClaim(); scroll.start()"),
    "claim-confirm-fee-estimate": ({"settings": dict(NAMES_SETTINGS, settings=dict(SETTINGS["settings"], guide_done=["2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD"])), "claim_call": CLAIM_CALL, "pre_claim_summary": WALLET_PUBLIC_SUMMARY},
                                   {"get_config": CONFIG, "granted_accounts": GRANTED, "account_balances": []}, "root.beginClaim(); scroll.start()"),
    "claim-fee-over": ({"settings": ME_GUIDE, "accounts": ME_ACCOUNTS, "list": SMALL_LIST, "claim_call": SMALL_CALL, "pre_claim_summary": small_summary("161")},
                       ME_ON, "scroll.start()", "root.beginClaim()"),
    "claim-fee-over-390": ({"settings": ME_GUIDE, "accounts": ME_ACCOUNTS, "list": SMALL_LIST, "claim_call": SMALL_CALL, "pre_claim_summary": small_summary("161")},
                           ME_ON, "root.width = 390; scroll.start()", "root.beginClaim()"),
    "claim-fee-under": ({"settings": ME_GUIDE, "accounts": ME_ACCOUNTS, "claim_call": dict(CLAIM_CALL, amount="900000", amount_display="900,000 LEZ"), "pre_claim_summary": small_summary("900000")},
                        ME_ON, "scroll.start()", "root.beginClaim()"),
    # Vest 0.11.5: the list says 161 to claim and 24,839 locked; by Check claim 216 can be claimed. All
    # that is left is still 25,000 (total minus claimed), never 216 + 24,839 = 25,055.
    "claim-fee-later-read": ({"settings": ME_GUIDE, "accounts": ME_ACCOUNTS, "list": SMALL_LIST, "claim_call": dict(CLAIM_CALL, amount="216", amount_display="216 LEZ"),
                              "pre_claim_summary": small_summary("216")},
                             ME_ON, "scroll.start()", "root.beginClaim()"),
    # Vest 0.11.5: once Names Wallet has sent the create, Paying out says to wait, not to finish or withdraw it.
    "sent-request-reason": ({"settings": ME_LEZ, "accounts": ME_ACCOUNTS}, ME_ON,
                            "root.tab = 'pay'; amountField.text = '5000'",
                            "root.busy = true; root.workingOn = 'create'; root.writeRequest = ({ request: 'ab', kind: 'call', state: 'sent', tx: '" + SENT_TX + "' }); "
                            "root.resultAt = 'create'; root.resultFor = ''; root.say(Logic.sentWaitingLine(root.writeRequest), false); page.contentY = page.contentHeight - page.height - 420"),
    # Vest 0.11.5: a create request is open in Names Wallet; grey Check claim and Add schedule say why at once.
    "grey-check-claim-reason": ({"settings": ME_GUIDE, "accounts": ME_ACCOUNTS, "list": SMALL_LIST}, ME_ON,
                                "scroll.start()", "root.busy = true; root.workingOn = 'create'; root.writeRequest = ({ request: 'ab', kind: 'call', state: 'pending' })"),
    # Vest 0.11.5: a claim of schedule 1 is open in Names Wallet; schedule 0's claim part is hidden and says why.
    "claim-waits-for-other-reason": ({"settings": ME_GUIDE, "accounts": ME_ACCOUNTS, "list": TWO_LIST}, ME_ON,
                                     "scroll.start()",
                                     "root.confirm = ({ id: '1', isPrivate: false, isToken: false, amountDisplay: '230 LEZ', feeText: '', fee: { ok: true, message: '', alarm: false } }); "
                                     "root.claimRequest = ({ request: 'cd', kind: 'call', state: 'pending', scheduleId: '1' }); root.busy = true; root.workingOn = 'claim'"),
    # Vest 0.11.5: a send Names Wallet refused points to its Activity page.
    "send-refused-activity": ({"settings": ME_LEZ, "accounts": ME_ACCOUNTS}, ME_ON,
                              "root.tab = 'pay'; amountField.text = '5000'",
                              "root.resultAt = 'create'; root.resultFor = ''; root.say(Logic.sendFailedLine({ state: 'failed', error: \"the wallet couldn't send it\" }, 'the new schedule'), true, '', true); "
                              "page.contentY = page.contentHeight - page.height - 420"),
    "create-fee-note": ({"settings": DONE_GUIDE}, WALLET_ON, "root.tab = 'pay'; scroll.start()", "page.contentY = 900"),
    "create-fee-note-390": ({"settings": DONE_GUIDE}, WALLET_ON, "root.width = 390; root.tab = 'pay'; scroll.start()"),
    "wallet-folder-create-sheet": ({"settings": WALLET_OPEN}, {"__missing": True}, "root.tab = 'pay'; scroll.start()",
        "root.walletCreateSheet = { sheet: Logic.walletActionSheet('create', { kind: 'linear', amountDisplay: '25 LEZ', toLabel: 'bob', creator: '" + ME + "', feeLine: Logic.createFeeNote('wallet', root.lezFees, root.nativeDecimals) }, root.names) }"),
    # Creating LEZ schedules: what it costs, and too little to be worth claiming or paying for.
    "create-tiny": ({"settings": ME_LEZ, "accounts": ME_ACCOUNTS}, ME_ON, "root.tab = 'pay'; amountField.text = '25'; scroll.start()"),
    "create-tiny-390": ({"settings": ME_LEZ, "accounts": ME_ACCOUNTS}, ME_ON, "root.width = 390; root.tab = 'pay'; amountField.text = '25'; scroll.start()"),
    "create-worth": ({"settings": ME_LEZ, "accounts": ME_ACCOUNTS}, ME_ON, "root.tab = 'pay'; amountField.text = '9000000'; scroll.start()"),
    "create-short": ({"settings": ME_LEZ, "accounts": ME_ACCOUNTS}, ME_ON, "root.tab = 'pay'; amountField.text = '29000000'; scroll.start()"),
    "create-tiny-milestones": ({"settings": ME_LEZ, "accounts": ME_ACCOUNTS}, ME_ON, "root.tab = 'pay'; root.cKind = 'milestone'; root.cTranches = ['100', '200']; root.trancheCount = 2; root.trancheEdits += 1; scroll.start()"),
    # The calendar open: in a 390 px Basecamp window Vest itself gets 289 px, and the field 205.
    "create-calendar": ({"settings": ME_LEZ, "accounts": ME_ACCOUNTS}, ME_ON, "root.tab = 'pay'", "startField.show(); page.contentY = 450; calendar.start()"),
    "create-calendar-289": ({"settings": ME_LEZ, "accounts": ME_ACCOUNTS}, ME_ON, "root.width = 289; root.tab = 'pay'", "startField.show(); page.contentY = 850; calendar.start()"),
    "create-calendar-390": ({"settings": ME_LEZ, "accounts": ME_ACCOUNTS}, ME_ON, "root.width = 390; root.tab = 'pay'", "startField.show(); page.contentY = 750; calendar.start()"),
    "create-calendar-end-470": ({"settings": ME_LEZ, "accounts": ME_ACCOUNTS}, ME_ON, "root.width = 470; root.tab = 'pay'", "endField.show(); page.contentY = 550; calendar.start()"),
    # Reading tokens and the chain comes and goes; Create must not move (`still` complains if it does).
    "create-still": ({"settings": ME_LEZ, "accounts": ME_ACCOUNTS}, ME_ON, "root.tab = 'pay'; scroll.start()", "still.start()"),
    "create-still-390": ({"settings": ME_LEZ, "accounts": ME_ACCOUNTS}, ME_ON, "root.width = 390; root.tab = 'pay'; scroll.start()", "still.start()"),
    "create-updating-390": ({"settings": ME_LEZ, "accounts": ME_ACCOUNTS}, ME_ON, "root.width = 390; root.tab = 'pay'", "root.tokenHoldingsLoaded = false; root.tokenHoldingsLoading = true"),
    "create-updating": ({"settings": ME_LEZ, "accounts": ME_ACCOUNTS}, ME_ON, "root.tab = 'pay'", "root.tokenHoldingsLoading = true"),
    "pay-chain-lines": ({"settings": ME_LEZ, "accounts": ME_ACCOUNTS}, ME_ON, "root.tab = 'pay'; scroll.start()", "root.scanProblem = 'no answer'"),
    "claimable-chain-lines": ({"settings": ME_LEZ, "accounts": ME_ACCOUNTS}, ME_ON, "", "root.scanProblem = 'no answer'"),
    "claim-approval-pending": ({"settings": dict(NAMES_SETTINGS, settings=dict(SETTINGS["settings"], guide_done=["2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD"])), "claim_call": CLAIM_CALL},
                               {"get_config": CONFIG, "granted_accounts": GRANTED, "account_balances": [],
                                "propose_call": {"request": "cd" * 16, "kind": "call", "state": "pending"},
                                "request_status": {"request": "cd" * 16, "kind": "call", "state": "pending"}},
                               "root.beginClaim(); later.start(); scroll.start()"),
    "claim-result": ({"settings": dict(NAMES_SETTINGS, settings=dict(SETTINGS["settings"], guide_done=["2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD"])), "claim_call": CLAIM_CALL},
                     {"get_config": CONFIG, "granted_accounts": GRANTED, "account_balances": [],
                      "propose_call": {"request": "cd" * 16, "kind": "call", "state": "pending"},
                      "request_status": {"request": "cd" * 16, "kind": "call", "state": "done", "tx": "c5d782913d8819b009c8d15815697b20a59b71f2568d2cd976165af267b7b8fd"}},
                     "root.beginClaim(); later.start(); scroll.start()"),
    "recipient-cancelled": ({"settings": DONE_GUIDE, "list": CANCELLED}, WALLET_ON, "root.guideOpen = false"),
    "create-linear": ({"settings": DONE_GUIDE}, WALLET_ON, "root.tab = 'pay'; root.cKind = 'linear'; page.contentY = 360"),
    "create-cliff": ({"settings": DONE_GUIDE}, WALLET_ON, "root.tab = 'pay'; root.cKind = 'cliff-linear'; page.contentY = 360"),
    "create-milestone": ({"settings": DONE_GUIDE}, WALLET_ON, "root.tab = 'pay'; root.cKind = 'milestone'; page.contentY = 360"),
    # Type 100 / 200 / 300, remove the first: the fields must read 200 / 300 (review finding 1).
    "milestone-remove": ({"settings": DONE_GUIDE}, WALLET_ON,
        "root.tab = 'pay'; root.cKind = 'milestone'; root.cTranches = ['', '', '']; root.trancheCount = 3; page.contentY = 360",
        "var find = function(it, n) { if (it.objectName === n) return it; var c = it.children || []; for (var i = 0; i < c.length; i++) { var r = find(c[i], n); if (r) return r } return null };"
        " ['100', '200', '300'].forEach(function(v, i) { find(root, 'vest.milestoneField-' + i).text = v });"
        " root.cTranches.splice(0, 1); root.trancheCount = root.cTranches.length;"
        " Qt.callLater(function() { var got = [0, 1].map(function(i) { var f = find(root, 'vest.milestoneField-' + i); return f ? f.text : 'none' }).join('/') + (find(root, 'vest.milestoneField-2') ? ' and a third field' : '');"
        " if (got !== '200/300') console.warn('milestone fields after removing the first: ' + got) })"),
    "payee-address": ({"settings": DONE_GUIDE, "resolve_name": {"ok": True, "account": "11" * 32, "base58": "2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD"}}, WALLET_ON,
                 "root.tab = 'pay'; beneficiaryField.text = '2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD'; root.checkPayee(); page.contentY = 560"),
    "payee-names": ({"settings": NAMES_SETTINGS}, {"get_config": dict(CONFIG, features=["call_reads_clock"]), "granted_accounts": GRANTED, "account_balances": [],
                     "resolve": {"name": "alice", "display": "alice.lez", "account": "2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD", "forward": None, "lapsed": False}},
                    "root.guideOpen = false; root.tab = 'pay'; beneficiaryField.text = 'alice'; root.checkPayee(); page.contentY = 560"),
    "payee-names-unknown": ({"settings": NAMES_SETTINGS}, {"get_config": dict(CONFIG, features=["call_reads_clock"]), "granted_accounts": GRANTED, "account_balances": [], "resolve": None},
                    "root.guideOpen = false; root.tab = 'pay'; beneficiaryField.text = 'alcie'; root.checkPayee(); page.contentY = 560"),
    "create-names-018": ({"settings": NAMES_SETTINGS}, {"get_config": dict(CONFIG, features=["call_reads_clock"]), "granted_accounts": GRANTED, "account_balances": []},
                         "root.guideOpen = false; root.tab = 'pay'; page.contentY = page.contentHeight - page.height"),
    "receipt": ({"settings": DONE_GUIDE}, WALLET_ON,
                "root.tab = 'pay'; root.receipt = { id: 3, amountDisplay: '1 LEZ', kind: 'linear', start: 1795251600000, cliff: -1, end: 1795338000000, cancelable: true, transferable: false, fromAddr: 'BawxwquWtPEVcrwSFftD6jS3XFxZNv4qYrV8pkyo9mu7', fromName: 'jefdiesel', toAddr: 'CCVd76Tk3WvFb63Wbuu4exMeLRTbSuMWHqxuvysapKnk', toName: 'jef04', tx: '1678b0' + 'ab'.repeat(29) + '131d', code: 'c798db' + 'cd'.repeat(13) + '09bc' }"),
    "picker-open": ({"settings": DONE_GUIDE}, WALLET_ON,
                "root.tab = 'pay'; root.cKind = 'linear'; startField.show(); page.contentY = 560"),
    "picker-cliff": ({"settings": DONE_GUIDE}, WALLET_ON,
                "root.tab = 'pay'; root.cKind = 'cliff-linear'; endField.show(); page.contentY = 560"),
    "picker-done": ({"settings": DONE_GUIDE}, WALLET_ON,
                "root.tab = 'pay'; root.cKind = 'linear'; startField.show(); startField.done(); endField.show(); endField.shiftMonth(1); endField.done(); page.contentY = 560"),
    "create-names": ({"settings": NAMES_SETTINGS}, {"get_config": CONFIG, "granted_accounts": GRANTED, "account_balances": []}, "root.tab = 'pay'"),
    "confirm-cancel": ({"settings": DONE_GUIDE}, WALLET_ON, "root.tab = 'pay'; root.askGrave('cancel', root.mySchedules[0])"),
    "settings": ({"settings": NAMES_SETTINGS}, {"get_config": CONFIG, "granted_accounts": GRANTED, "account_balances": []}, "root.tab = 'settings'"),
    "old-wallet-folder-setting": ({"settings": OLD_WALLET}, WALLET_ON, ""),
    "no-wallet": ({"settings": FIRST}, {"__packages": [{"name": "vesting", "type": "core", "category": "finance"}]}, ""),
    "choose-wallet": ({"settings": FIRST}, dict(WALLET_ON, __packages=[NAMES_ROW, {"name": "xwallet", "type": "core", "category": "wallet", "displayName": "X Wallet"}]), ""),
    "unsupported-wallet": ({"settings": FIRST}, {"get_config": {"zone": CONFIG["zone"], "features": []}, "__packages": [{"name": "oldwallet", "type": "core", "category": "wallet", "displayName": "Old Wallet"}]}, ""),
    "menu-badges": ({"settings": DONE_GUIDE, "list": INCOMING}, WALLET_ON, ""),
    "claimable-detail": ({"settings": DONE_GUIDE, "list": INCOMING}, WALLET_ON, "", "root.recipientId = 2"),
    "unvested-list": ({"settings": DONE_GUIDE, "list": INCOMING}, WALLET_ON, "", "root.tab = 'unvested'"),
    "unvested-detail": ({"settings": DONE_GUIDE, "list": INCOMING}, WALLET_ON, "", "root.tab = 'unvested'; root.recipientId = 3; page.contentY = 300"),
    "unvested-add-by-code": ({"settings": DONE_GUIDE, "list": INCOMING}, WALLET_ON, "", "root.tab = 'unvested'; page.contentY = page.contentHeight - page.height"),
    "two-deployments": ({"settings": DONE_GUIDE, "list": EARLIER}, WALLET_ON, ""),
    "two-deployments-detail": ({"settings": DONE_GUIDE, "list": EARLIER}, WALLET_ON, "", "root.recipientId = 1000000000"),
    # Vest 0.10.1 (vt1 item 4): Settings at 390 px name the earlier Vest (its token's name from the
    # earlier schedule in the list), and the boxes' hints fit.
    "settings-earlier-390": ({"settings": DONE_GUIDE, "list": EARLIER}, WALLET_ON, "root.width = 390; root.tab = 'settings'; networkDetails.open = true",
                             "page.contentY = Math.max(0, networkDetails.mapToItem(page.contentItem, 0, 0).y - 16)"),
    "settings-earlier-390-boxes": ({"settings": DONE_GUIDE, "list": EARLIER}, WALLET_ON, "root.width = 390; root.tab = 'settings'; networkDetails.open = true; scroll.start()"),
    # Vest 0.10.3 (vt3): TKNA in whole tokens at 390 px: the claim detail, and Create with "1.5" typed.
    "tkna-detail-390": ({"settings": DONE_GUIDE, "list": TKNA_LIST, "token_holdings": TKNA_HOLDINGS}, WALLET_ON, "root.width = 390", "root.recipientId = 2"),
    "tkna-create-390": ({"settings": DONE_GUIDE, "list": {"ok": True, "time": NOW, "names": {}, "schedules": []}, "token_holdings": TKNA_HOLDINGS}, WALLET_ON,
                        "root.width = 390; root.tab = 'pay'; root.cKind = 'linear'",
                        "root.cAssetMode = 'holding'; root.cTokenDef = '" + TKNA_B58 + "'; amountField.text = '1.5'; page.contentY = Math.max(0, amountField.mapToItem(page.contentItem, 0, 0).y - 200)"),
    "unvested-empty": ({"settings": DONE_GUIDE, "list": {"ok": True, "time": NOW, "names": {}, "schedules": []}}, WALLET_ON, "", "root.tab = 'unvested'"),
    "scanning": ({"settings": DONE_GUIDE, "list": INCOMING}, WALLET_ON, "", "root.scan = { ok: true, from_block: 38700, to_block: 40699, tip: 45883, done: false }"),
    "new-schedule": ({"settings": DONE_GUIDE, "list": INCOMING, "discover": SCAN_NEW}, WALLET_ON, ""),
    "scan-loop": ({"settings": DONE_GUIDE, "list": INCOMING, "__discover_seq": SCAN_LOOP}, WALLET_ON, ""),
    "scan-problem": ({"settings": DONE_GUIDE, "list": INCOMING, "discover": {"ok": False, "error": "The network is busy (rate limited); try again in a minute"}}, WALLET_ON, ""),
    "narrow": ({"settings": DONE_GUIDE, "list": INCOMING, "discover": SCAN_NEW}, WALLET_ON, "root.width = 560"),
    "narrow-unvested": ({"settings": DONE_GUIDE, "list": INCOMING}, WALLET_ON, "root.width = 560", "root.tab = 'unvested'; root.recipientId = 3"),
    "chose-other-wallet": ({"settings": DONE_GUIDE}, dict(WALLET_ON, __packages=[NAMES_ROW, {"name": "xwallet", "type": "core", "category": "wallet", "displayName": "X Wallet"}]),
                           "wallet.chooseWallet('xwallet'); root.tab = 'settings'"),
    # Vest 0.11.0: read-only mode without a wallet + LEZ wallet folder signer flows.
    "readonly-no-wallet": ({"settings": READONLY_SETTINGS, "list": INCOMING}, {"__missing": True}, ""),
    "wallet-folder-setup": ({"settings": READONLY_SETTINGS, "list": INCOMING}, {"__missing": True}, "root.openWalletSetup()"),
    "wallet-folder-locked": ({"settings": WALLET_LOCKED, "list": INCOMING}, {"__missing": True}, ""),
    "wallet-folder-public-claim": ({"settings": WALLET_OPEN, "pre_claim_summary": WALLET_PUBLIC_SUMMARY}, {"__missing": True}, "", "root.beginClaim(); scroll.start()"),
    "wallet-folder-private-claim-covered": ({"settings": WALLET_OPEN, "pre_claim_summary": WALLET_PRIVATE_COVERED}, {"__missing": True}, "", "root.beginPrivateClaim('Private/3DyBfLzS7f9yJeKHsQ2FoLxNbyAvKMq4QEo1WdLm8vZR'); scroll.start()"),
    "wallet-folder-private-claim-short": ({"settings": WALLET_OPEN, "pre_claim_summary": WALLET_PRIVATE_SHORT}, {"__missing": True}, "", "root.beginPrivateClaim('Private/3DyBfLzS7f9yJeKHsQ2FoLxNbyAvKMq4QEo1WdLm8vZR'); scroll.start()"),
    "wallet-folder-proving": ({"settings": WALLET_OPEN, "pre_claim_summary": WALLET_PRIVATE_COVERED,
                               "claim_private_start": {"ok": True, "job": "pc-1", "schedule_id": 0, "status": "running", "started_ms": NOW},
                               "claim_private_status": {"ok": True, "job": "pc-1", "schedule_id": 0, "status": "running", "started_ms": NOW, "elapsed_ms": 42000}},
                              {"__missing": True},
                              "root.beginPrivateClaim('Private/3DyBfLzS7f9yJeKHsQ2FoLxNbyAvKMq4QEo1WdLm8vZR')",
                              "root.confirmWalletPrivateClaim(); scroll.start()"),
    "wallet-folder-sending": ({"settings": WALLET_OPEN,
                               "wallet_send_start": {"ok": True, "job": "ws-1", "kind": "create", "state": "running", "started_ms": NOW},
                               "wallet_send_status": {"ok": True, "job": "ws-1", "kind": "create", "state": "running", "started_ms": NOW, "elapsed_ms": 80000}},
                              {"__missing": True},
                              "root.tab = 'pay'; root.cKind = 'linear'; beneficiaryField.text = '2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD'; amountField.text = '100'",
                              "root.busy = true; root.workingOn = 'create'; root.walletSendJob = { job: 'ws-1', kind: 'create', workingOn: 'create', resultAt: 'create', resultFor: '', scheduleId: '', startedAt: Date.now() - 80000, pollNote: '' }; scroll.start()"),
    "wallet-folder-send-poll-failed": ({"settings": WALLET_OPEN,
                                        "wallet_send_start": {"ok": True, "job": "ws-1", "kind": "create", "state": "running", "started_ms": NOW},
                                        "wallet_send_status": {"ok": False, "error": "Basecamp refused the call (wallet_send_status): timeout."}},
                                       {"__missing": True},
                                       "root.tab = 'pay'; root.cKind = 'linear'; beneficiaryField.text = '2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD'; amountField.text = '100'",
                                       "root.busy = true; root.workingOn = 'create'; root.walletSendJob = { job: 'ws-1', kind: 'create', workingOn: 'create', resultAt: 'create', resultFor: '', scheduleId: '', startedAt: Date.now() - 80000, pollNote: '' }; root.pollWalletSend(); scroll.start()"),
    # Job D: Add token sheet (wallet-folder mode), token id on created schedule, receiver needs holding, payer's token at Names receive address.
    "add-token-sheet": ({"settings": WALLET_OPEN,
                         "token_setup_plan": {
                             "ok": True, "signer": "wallet",
                             "definition": "7ktZK7a28phex41kcsct6YBHQt38MMezsoecq1UuiKFh",
                             "name": "ACME", "symbol": None, "decimals": 0,
                             "total_supply": "50000000", "total_supply_display": "50,000,000 base units of ACME",
                             "token_program": PROFILE_PROGRAMS.get("token"),
                             "already_added": False, "ready": False, "resuming": False,
                             "needs_step1": True, "needs_step2": True, "account": None,
                             "account_balance": "0", "account_balance_display": "0 LEZ",
                             "step1_amount": "460900", "step1_amount_display": lez("460900"),
                             "funder": "2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD",
                             "funder_balance": "28431410", "funder_balance_display": lez("28431410"),
                             "setup_fee": "336000", "setup_fee_display": lez("336000"),
                             "setup_reserve": "419000", "setup_reserve_display": lez("419000"),
                             "fund_target": "460900", "fund_target_display": lez("460900"),
                             "transfer_fee": "123200", "transfer_fee_display": lez("123200"),
                             "transfer_reserve": "153200", "transfer_reserve_display": lez("153200"),
                             "total_needed": "614100", "total_needed_display": lez("614100"),
                             "covered": True, "short_by": "0", "short_by_display": "0 LEZ"
                         }},
                        {"__missing": True},
                        "root.tab = 'settings'",
                        "root.openAddToken('settings', '7ktZK7a28phex41kcsct6YBHQt38MMezsoecq1UuiKFh'); scroll.start()"),
    "token-created-receipt": ({"settings": WALLET_OPEN},
                              {"__missing": True},
                              "root.tab = 'pay'",
                              "root.receipt = { id: 7, amountDisplay: '5,000 base units of ACME', kind: 'linear', start: 1795200000000, cliff: 0, end: 1826736000000, cancelable: true, transferable: false, tokenAddr: '7ktZK7a28phex41kcsct6YBHQt38MMezsoecq1UuiKFh', tokenName: 'ACME', fromAddr: '2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD', fromName: 'alice', toAddr: '4J7bxxExampleReceiver111111111111111111111111', toName: '', tx: 'ab12cd34ef567890', code: '5T7AzScheduleCode111111111111111111111111111' }; scroll.start()"),
    "receiver-needs-holding": ({"settings": WALLET_OPEN,
                                "list": {"ok": True, "time": NOW, "names": {ME: "alice"}, "schedules": [
                                    schedule(9, {"type": "linear", "start": NOW - 30 * DAY, "end": NOW + 330 * DAY}, "5000", "0", "450",
                                             {"beneficiary": True, "creator": False, "cancel_authority": False, "milestone_authority": False},
                                             token="64" * 32, is_token=True, token_base58="7ktZK7a28phex41kcsct6YBHQt38MMezsoecq1UuiKFh",
                                             token_name="ACME", symbol=None, decimals=0,
                                             total_display="5,000 base units of ACME", claimed_display="0 base units of ACME",
                                             claimable_display="450 base units of ACME", locked_display="4,550 base units of ACME")
                                ]},
                                "token_holdings": {"ok": True, "token_program": PROFILE_PROGRAMS.get("token"), "holdings": [], "added_tokens": []}},
                               {"__missing": True},
                               "root.tab = 'claimable'",
                               "scroll.start()"),
    "payer-token-receive-address": ({"settings": NAMES_SETTINGS,
                                     "token_holdings": {
                                         "ok": True,
                                         "token_program": PROFILE_PROGRAMS.get("token"),
                                         "holdings": [],
                                         "added_tokens": [{
                                             "definition": "7ktZK7a28phex41kcsct6YBHQt38MMezsoecq1UuiKFh",
                                             "definition_hex": "64" * 32,
                                             "name": "ACME", "symbol": None, "decimals": 0,
                                             "total_supply": "50000000",
                                             "total_supply_display": "50,000,000 base units of ACME",
                                             "token_program": PROFILE_PROGRAMS.get("token"),
                                             "account": None
                                         }]
                                     }},
                                    {"get_config": {"features": ["call_reads_clock", "call_reaches_tokens", "call_prefer"], "zone": PROFILE.get("zone_id", ""), "channel": PROFILE.get("channel_id", ""), "sequencer": PROFILE.get("rpc", "")},
                                     "granted_accounts": {"connected": True, "accounts": [{"account": "Public/2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD", "account_kind": "public"}]},
                                     "account_balances": [{"account": "Public/2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD", "account_kind": "public", "balance": "28431410"}]},
                                    "root.tab = 'pay'",
                                    "root.cAssetMode = 'holding'; root.cTokenDef = '7ktZK7a28phex41kcsct6YBHQt38MMezsoecq1UuiKFh'"),
    # Vest 0.11.3 #1: private claim fails in Names Wallet -> red result line stays visible in Vest.
    "private-claim-failed": ({"settings": DONE_GUIDE,
                              "private_claim_call": {
                                  "ok": True, "program": SAMPLE_PROGRAM,
                                  "account": "Private/3DyBfLzS7f9yJeKHsQ2FoLxNbyAvKMq4QEo1WdLm8vZR",
                                  "caller": "Public/2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD",
                                  "caller_hex": ME, "amount": "31333", "amount_display": lez("31333"),
                                  "is_token": False, "summary": "Claim privately",
                                  "disclosure": WALLET_DISCLOSURE,
                                  "call": {"programs": [], "accounts": [], "instruction_hex": "05"}
                              }},
                             {"get_config": dict(CONFIG, features=["call_reads_clock", "private_call_signer"]),
                              "granted_accounts": {"connected": True, "accounts": [
                                  {"account": "Public/2BhKj8RUHy3bhKXGrxpYy1sZgVNXfcG3kGSbZ1EZfGrD", "account_kind": "public"},
                                  {"account": "Private/3DyBfLzS7f9yJeKHsQ2FoLxNbyAvKMq4QEo1WdLm8vZR", "account_kind": "private"}
                              ]},
                              "account_balances": [],
                              "propose_private_call": {"request": "ef" * 16, "kind": "private_call", "state": "pending"},
                              "request_status": {"request": "ef" * 16, "kind": "private_call", "state": "failed",
                                                 "error": "Names can't make the proof a private change needs on this computer: RISC0_PROVER=local asks for it inside names, and this names was built without that (the local-prove feature). Unset RISC0_PROVER to use r0vm, then try again. Nothing was sent."}},
                             "root.claimDest = 'Private/3DyBfLzS7f9yJeKHsQ2FoLxNbyAvKMq4QEo1WdLm8vZR'; root.beginPrivateClaim('Private/3DyBfLzS7f9yJeKHsQ2FoLxNbyAvKMq4QEo1WdLm8vZR'); scroll.start()"),
    # Vest 0.11.3 #2 + #3: read-only network schedules (no wallet connected): no side badges,
    # "Schedules on the network", "unlocked" (not "to claim"), no radio affordance, short TKNA decimals.
    "readonly-network-schedules": ({"settings": READONLY_SETTINGS,
                                    "list": {"ok": True, "time": NOW, "names": {}, "schedules": [
                                        schedule("39hqYg11111111111111111111111111111111111wkyA",
                                                 {"type": "linear", "start": NOW - 2 * DAY, "end": NOW - DAY},
                                                 "2", "0", "2",
                                                 {"beneficiary": False, "creator": False, "cancel_authority": False, "milestone_authority": False},
                                                 number=794, read_only=True,
                                                 token="a1" * 32, token_base58="F21hegrubm5UKSFQ8MienJXEqMrHL4J46GZUy9MBXEnk",
                                                 token_name="Names", symbol="Names", decimals=0, is_token=True,
                                                 total_display="2 Names", claimed_display="0 Names", claimable_display="2 Names", locked="0", locked_display="0 Names",
                                                 address="39" * 32, address_base58="39hqYg11111111111111111111111111111111111wkyA"),
                                        schedule("7D2a3e11111111111111111111111111111111111pWj4",
                                                 {"type": "linear", "start": NOW - 2 * DAY, "end": NOW - DAY},
                                                 "2", "0", "2",
                                                 {"beneficiary": False, "creator": False, "cancel_authority": False, "milestone_authority": False},
                                                 read_only=True, decimals=0,
                                                 total_display="2 LEZ", claimed_display="0 LEZ", claimable_display="2 LEZ", locked="0", locked_display="0 LEZ",
                                                 address="7d" * 32, address_base58="7D2a3e11111111111111111111111111111111111pWj4"),
                                        schedule("DkCka911111111111111111111111111111111111CTXQ",
                                                 {"type": "linear", "start": NOW - 60 * DAY, "end": NOW + 30 * DAY},
                                                 str(5 * E18), "1725970833333333333", "3274029166666666667",
                                                 {"beneficiary": False, "creator": False, "cancel_authority": False, "milestone_authority": False},
                                                 read_only=True,
                                                 token=TKNA_HEX, token_base58=TKNA_B58, token_name="TKNA", symbol="TKNA", decimals=18, is_token=True,
                                                 total_display="5 TKNA", claimed_display="1.725970833333333333 TKNA",
                                                 claimable_display="3.274029166666666667 TKNA", locked="0", locked_display="0 TKNA",
                                                 address="dc" * 32, address_base58="DkCka911111111111111111111111111111111111CTXQ"),
                                    ]}},
                                   {"__missing": True},
                                   "scroll.start()"),
}

BRIDGE = r"""
    width: 1250; height: %(height)s
    property int renderDiscoverCalls: 0
    property var logos: QtObject {
        function callModuleAsync(module, method, args, callback, timeout) {
            var reply = callModule(module, method, args)
            Qt.callLater(function() { callback(reply) })
        }
        function callModule(module, method, args) {
            var answers = %(answers)s
            var na = %(names)s
            if (module === "package_manager")
                return na.__packages ? JSON.stringify(na.__packages) : ""
            if (module === "names" || module === "xwallet" || module === "oldwallet") {
                if (na.__missing) return "Module not connected: " + module
                var v = na[method]
                if (module === "xwallet" && method === "get_config" && v) v = Object.assign({}, v, { wallet_sdk: { name: "names-wallet", version: "1.0", app: "xwallet_ui" } })
                return JSON.stringify(JSON.stringify(v === undefined ? { success: false, value: null, error: "not in this scenario" } : { success: true, value: v, error: null }))
            }
            if (module !== "vesting") return ""
            if (method === "discover" && answers.__discover_seq) {
                var seq = answers.__discover_seq
                return JSON.stringify(JSON.stringify(seq[Math.min(root.renderDiscoverCalls++, seq.length - 1)]))
            }
            if (method === "claim_private_status" && args && String(args[0] || "") === "" && answers.__resume_proving !== true)
                return JSON.stringify(JSON.stringify({ ok: true, status: "idle" }))
            if (method === "wallet_send_status" && args && String(args[0] || "") === "" && answers.__resume_send !== true)
                return JSON.stringify(JSON.stringify({ ok: true, state: "idle" }))
            var a = answers[method]
            // Basecamp may hand the module's JSON text encoded once more.
            return a === undefined ? JSON.stringify(JSON.stringify({ ok: false, error: "no answer in this scenario" })) : JSON.stringify(JSON.stringify(a))
        }
    }
    function renderFind(item, name) {
        if (item.objectName === name) return item
        for (var i = 0; i < item.children.length; i++) { var hit = renderFind(item.children[i], name); if (hit) return hit }
        return null
    }
    // Complains when any visible part of an open calendar is outside the window's width, or its
    // Hours and Minutes boxes don't line up.
    function renderOutside(item) {
        if (!item.visible) return ""
        var x = item.mapToItem(root, 0, 0).x
        if (item.width > 0 && (x < 0 || x + item.width > root.width)) return (item.text || String(item)) + " at " + x + ".." + (x + item.width)
        for (var i = 0; i < item.children.length; i++) { var hit = renderOutside(item.children[i]); if (hit) return hit }
        return ""
    }
    Timer {
        id: calendar; interval: 300
        onTriggered: {
            var open = startField.open ? startField : endField
            var out = renderOutside(open)
            if (out) console.warn("Calendar outside the window: " + out)
            var h = renderFind(open, "dateTime.hours"), m = renderFind(open, "dateTime.minutes")
            if (h && m && Math.abs(h.x - m.x) > 0.5) console.warn("Hours at " + h.x + ", Minutes at " + m.x)
        }
    }
    Timer {
        id: still; interval: 120; repeat: true
        property int step: 0
        property real y0: 0
        readonly property var states: [
            ["tokens being read again", function() { root.tokenHoldingsLoading = true }],
            ["tokens read", function() { root.tokenHoldingsLoading = false }],
            ["first read of tokens", function() { root.tokenHoldingsLoaded = false; root.tokenHoldingsLoading = true }],
            ["first read done", function() { root.tokenHoldingsLoaded = true; root.tokenHoldingsLoading = false }],
            ["chain being read", function() { root.scan = { ok: true, from_block: 38700, to_block: 40699, tip: 45883, done: false } }],
            ["chain problem", function() { root.scanProblem = "no answer" }],
            ["list still loading", function() { root.scanProblem = ""; root.listQuietLine = "Still loading your schedules…" }],
            ["all quiet", function() { root.listQuietLine = ""; root.scan = { ok: true, tip: 45883, done: true } }]
        ]
        onTriggered: {
            var y = renderFind(root, "vest.createButton").mapToItem(column, 0, 0).y
            if (step === 0) y0 = y
            else if (Math.abs(y - y0) > 0.5) console.warn("Create moved by " + (y - y0) + " px: " + states[step - 1][0])
            if (step === states.length) { stop(); return }
            states[step][1]()
            step += 1
        }
    }
    Timer { id: later; interval: 400; onTriggered: root.confirmClaim() }
    Timer { id: scroll; interval: 2600; onTriggered: page.contentY = Math.max(0, page.contentHeight - page.height) }
    Timer { interval: 300; running: true; onTriggered: { %(scenario)s; shot.start(); lateShot.start() } }
    Timer { id: lateShot; interval: 1400; onTriggered: { %(late)s } }
    Timer { id: shot; interval: 2900; onTriggered: root.grabToImage(function(result) { result.saveToFile("%(out)s"); Qt.quit() }) }
"""


def main():
    qml, out_dir = sys.argv[1], sys.argv[2]
    wanted = sys.argv[3:] or list(SCENARIOS)
    source = open(os.path.join(HERE, "..", "qml", "Main.qml")).read()
    marker = "Item {\n    id: root\n"
    assert marker in source, "Main.qml no longer starts the way the harness expects"
    os.makedirs(out_dir, exist_ok=True)
    failed = 0
    for name in wanted:
        extra, names, script = SCENARIOS[name][:3]
        late = SCENARIOS[name][3] if len(SCENARIOS[name]) > 3 else ""
        answers = {"settings": SETTINGS, "accounts": ACCOUNTS, "token_holdings": {"ok": True, "token_program": PROFILE_PROGRAMS.get("token"), "holdings": []},
                   "list": LIST, "now": {"ok": True, "time": NOW}, "set_accounts": {"ok": True},
                   "configure": {"ok": True}, "discover": SCAN_DONE,
                   "claim_private_status": {"ok": True, "status": "idle"},
                   "wallet_send_status": {"ok": True, "state": "idle"}}
        answers.update(extra)
        out = os.path.join(out_dir, name + ".png")
        bridge = BRIDGE % {"answers": json.dumps(answers), "names": json.dumps(names), "scenario": script or "0", "late": late or "0", "out": out, "height": int(os.environ.get("RENDER_HEIGHT", "700"))}
        with tempfile.NamedTemporaryFile("w", suffix=".qml", delete=False, dir=os.path.join(HERE, "..", "qml")) as handle:
            # The wallet a scenario chose is kept (QtQuick.LocalStorage) under the app's name: a
            # name of its own per run, so it never leaks into the next scenario or run.
            own = source.replace('app: "vesting_ui"', 'app: "render-%s-%d"' % (name, os.getpid()), 1)
            assert own != source, "Main.qml no longer names its app for the wallet"
            handle.write(own.replace(marker, marker + bridge, 1))
        try:
            result = subprocess.run([qml, handle.name], capture_output=True, text=True, timeout=60)
        except subprocess.TimeoutExpired:
            print(name, "FAILED: did not quit within 60 s")
            failed += 1
            continue
        finally:
            os.unlink(handle.name)
        problems = [
            l for l in result.stderr.splitlines()
            if l.strip()
            and "qt.qpa.fonts" not in l
            and "propagateSizeHints" not in l
            and "This plugin does not support createPlatformOpenGLContext!" not in l
        ]
        ok = result.returncode == 0 and os.path.exists(out) and not problems
        failed += 0 if ok else 1
        print(name, "ok" if ok else "FAILED", *problems[:8], sep="\n  " if problems else " ", flush=True)
    sys.exit(1 if failed else 0)


main()
