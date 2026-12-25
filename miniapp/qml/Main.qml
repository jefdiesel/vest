// Vest: pay tokens out over time, or claim what has vested to you (Logos RFP-017).
//
// Two ways to sign, plus a read-only view when no wallet is connected.
// The `vesting` core module (../module) reads the network: schedules, the clock, what is claimable,
// and builds calls. By default Vest signs through the person's Names Wallet (via NamesWallet.qml +
// NamesWalletSDK.mjs, copied unchanged from the Names repository's sdk/qml/), which keeps keys in
// its own app and shows its own approval screen. As an alternative, the person can open a local
// LEZ wallet folder directly in Vest (password kept in memory only, confirmation sheet before every
// write, non-blocking private proving). Without any signer, Vest opens on a working read-only view.
//
// Guides are built in: a "How it works" path for paying out and for receiving, shown on first run
// and one click from the header; the choices explained where they are made; what happens next
// after every action. All the words and the display logic are in logic.mjs, which the Node test
// runs. The look is the shared kit (./kit): one left-aligned column, at most 680 px.

import QtQuick
import QtQuick.Layouts
import Logos.Theme
import "logic.mjs" as Logic
import "kit"

Item {
    id: root
    objectName: "vest.root"
    property Look look: Look {}

    // ── The vesting module ─────────────────────────────────────────────────────────
    property var schedules: []                 // Logic.fromModule rows of `list`
    property var allScannedSchedules: []       // cached chain schedules across wallet switches / read-only
    property bool walletSwitchPending: false   // true after wallet open/close/disconnect until next `list`
    property var hiddenSchedules: []           // non-canonical token schedules hidden by `list`
    property var skippedNonCanonical: []       // non-canonical token schedules skipped by `discover`
    property var names: ({})                   // the module's name book: hex account -> name
    property var accounts: []                  // the accounts Vest may use (`accounts`)
    property bool accountsLoaded: false        // true once `accounts` has answered for the current signer
    property int accountsRetryCount: 0         // auto-retry counter if `accounts` fails while opening
    property double claimCheckStartedAt: 0     // elapsed counter start for Check claim
    property string claimCheckLabel: ""        // status label while Check claim runs
    property var info: null                    // `settings`: network, connection, signer
    onInfoChanged: {
        if (info && info.settings && Array.isArray(info.settings.added_tokens) && addedTokens.length === 0)
            addedTokens = Logic.filterAddedTokens(info.settings.added_tokens, info.network ? info.network.token_program : "")
        maybeResumePendingFinality()
    }
    property real effectiveTime: 0             // `now`: the network's clock
    property real effectiveTimeAt: 0           // this computer's time when effectiveTime was read (countdowns)
    readonly property bool bridgeReady: typeof logos !== "undefined" && !!logos.callModule
    readonly property bool chainOpen: info !== null && info.connected === true
    onChainOpenChanged: {
        if (chainOpen) {
            startScan()
            maybeResumePendingFinality()
            kickPendingPoll()
        }
    }

    // ── Signer seam: Names Wallet (default) or a local LEZ wallet folder ───────────
    property string namesInstallState: "unknown" // "unknown" | "installed" | "not_installed"
    property bool pkgManagerUnavailable: false
    property string connectErrorKind: ""         // "" | "not_installed" | "slow" | "other"
    property int namesProbeGen: 0
    property int namesConnectGen: 0
    NamesWallet { id: wallet; app: "vesting_ui"; bridge: typeof logos !== "undefined" ? logos : null; patience: root.namesInstallState === "installed" ? 10000 : 4000; fastProbe: root.namesInstallState !== "installed" }
    readonly property bool zoneMismatch: wallet.config !== null && info !== null && info.network !== null
        && Logic.zoneProblem(wallet.config, info.network.chain_id, root.networkName, info.network.zone_id, info.network.rpc) !== ""
    // "checking" | "missing" | "otherZone" | "disconnected" | "asking" | "connected"
    readonly property string namesState: root.zoneMismatch && (wallet.status === "connected" || wallet.status === "disconnected" || wallet.status === "asking") ? "otherZone" : wallet.status
    onNamesStateChanged: {
        if (namesState === "connected" || namesState === "disconnected" || namesState === "asking" || namesState === "otherZone" || namesState === "unsupported")
            namesInstallState = "installed"
        if (namesState === "connected") {
            connectError = ""
            connectErrorKind = ""
            if (!walletFolderMode) settingsWalletExpanded = false
        }
    }
    readonly property string namesProblem: namesState === "otherZone" ? Logic.otherZoneMessage(root.networkName) : wallet.problem
    readonly property bool walletFolderMode: info !== null && info.signer === "wallet"
    readonly property bool walletFolderOpen: walletFolderMode && info.wallet_open === true
    readonly property bool walletFolderLocked: walletFolderMode && !walletFolderOpen && info.wallet_locked === true
    // "" (read-only) | "names" | "wallet"
    readonly property string activeSigner: walletFolderOpen ? "wallet" : (namesState === "connected" && !walletFolderMode ? "names" : "")
    onActiveSignerChanged: {
        newFound = []
        maybeResumePendingFinality()
        kickPendingPoll()
    }
    readonly property bool hasSigner: activeSigner !== ""
    onHasSignerChanged: { newFound = []; invalidateReceiverDest(hasSigner) }
    function isWalletSigner() { return activeSigner === "wallet" }
    property bool walletSetupOpen: false       // inline folder setup inside the top banner
    property bool settingsWalletExpanded: false // LEZ wallet folder panel open in Settings
    property bool walletOpening: false
    property string walletError: ""
    property string walletDirInput: ""         // saved folder path only (password never kept here)
    property var walletCreateSheet: null       // wallet-folder Create confirmation sheet
    property var walletTransferSheet: null     // wallet-folder Transfer confirmation sheet
    property var walletPrivateJob: null        // {job, scheduleId, amountDisplay, isToken, startedAt, pollNote, pollFailures}
    property bool walletProvingResumeChecked: false
    property bool walletProvingResumeInFlight: false
    property int walletProvingResumeTries: 0
    property var walletSendJob: null           // {token, job, pendingStart, kind, workingOn, resultAt, resultFor, scheduleId, startedAt, startSentAt, pollNote, pollFailures, idleHits, sentValues, onDone, onFailed, fallbackError}
    property var detachedWalletSends: []       // wallet-folder sends detached via "Stop waiting here"
    property var detachedNamesActions: []      // Names Wallet sends detached via "Stop waiting here"
    property bool pendingActionPollInFlight: false
    property int walletSendTokenSeq: 0
    property bool walletSendResumeChecked: false
    property bool walletSendResumeInFlight: false
    property int walletSendResumeTries: 0
    readonly property bool walletWriteStarting: isWalletSigner() && busy && (
        workingOn === "create" || workingOn === "claim" || workingOn === "transfer" || workingOn === "add_token"
        || workingOn.indexOf("cancel:") === 0 || workingOn.indexOf("irrevocable:") === 0 || workingOn.indexOf("milestone:") === 0
    )
    readonly property var provingLock: Logic.walletProvingLock(walletPrivateJob, walletSendJob, walletWriteStarting)
    readonly property bool walletSendInlineShown: walletSendJob !== null && (
        (walletSendJob.kind === "create" && tab === "pay")
        || (walletSendJob.kind === "claim" && receiving && confirm !== null && String(confirm.id) === walletSendJob.scheduleId)
        || (walletSendJob.kind === "transfer" && receiving && selected !== null && String(selected.id) === walletSendJob.scheduleId)
        || (walletSendJob.kind === "add_token" && (addTokenSheet !== null || (receiving && confirm !== null && confirm.needsAtaSetup)))
        || ((walletSendJob.kind === "cancel" || walletSendJob.kind === "make_irrevocable" || walletSendJob.kind === "signal_milestone") && tab === "pay" && mySchedules.some(function(ms) { return String(ms.id) === walletSendJob.scheduleId }))
    )
    property bool connecting: false
    property string connectError: ""
    property var accessRequest: null           // the connect request while it waits
    property var claimRequest: null            // the claim request while it waits
    property var claimWatch: null              // its watch (withdraw)
    property var writeRequest: null            // a create, cancel, permanent, milestone or transfer while it waits
    property var writeWatch: null              // its watch (stop/withdraw)
    // Names Wallet 0.18+: its calls may read the network clock
    readonly property bool namesCanCall: wallet.features.indexOf("call_reads_clock") >= 0
    // Names Wallet 0.21+: its calls may reach the network token program's accounts (token
    // schedules created, claimed publicly, cancelled and changed through propose_call)
    readonly property bool namesReachesTokens: Logic.namesReachesTokens(wallet.features)
    // A token schedule can't be claimed to the public account until Names reaches token accounts:
    // "My public account" is not offered for it (round 5, R5-1). Wallet-folder mode signs directly.
    readonly property bool publicTokenClaimBlocked: !isWalletSigner() && !!selected && Logic.tokenWriteProblem(wallet.features, !Logic.isNative(selected.token), "claim") !== ""
    property var customTokenCheck: null        // R5-5: {text, checking, ok, error, name} for the typed token
    property int scanFailures: 0               // discover calls failed in a row (retried with backoff)
    property real scanFirstFailureAt: 0        // epoch ms of the first consecutive scan failure (red line only > 60 s)
    property int listGen: 0                    // bumped on readChain & immediate local schedule updates so stale list replies drop
    readonly property bool connected: hasSigner && chainOpen
    onConnectedChanged: {
        if (connected) {
            startScan()
            maybeResumePendingFinality()
            kickPendingPoll()
        } else {
            if (!chainOpen) resetScan()
            if (namesState !== "connected" && !walletFolderMode && accountsSent) {
                accountsSent = false
                call("set_accounts", ["[]"], function() {})
            }
            if (chainOpen) {
                maybeResumePendingFinality()
                kickPendingPoll()
            }
        }
    }
    // Creates, cancels, milestones and transfers need either an open wallet folder or Names Wallet 0.18+.
    readonly property bool canWrite: isWalletSigner() ? true : (activeSigner === "names" && namesCanCall)

    // ── View state ──────────────────────────────────────────────────────────────────
    property string tab: "claimable"           // claimable | unvested | pay | settings (the left menu)
    property bool guideOpen: false
    property string guideRole: "receive"
    property real tick: Date.now()
    property var recipientId: null
    onRecipientIdChanged: {
        if (!autoPick && (resultAt === "claim" || resultAt === "transfer")) {
            say("")
            resultAt = ""
            resultFor = ""
        }
        Qt.callLater(root.pickWorkingDest)
    }
    property var confirm: null                 // the claim, before Names Wallet is asked
    property var setupDone: null               // Vest 0.10.3: {id, line} once a holding set-up has landed
    // The "Set up:" line belongs to the one claim card after the set-up: it goes with that card
    // (sent, cancelled or left), never back on a later card of the same schedule.
    onConfirmChanged: if (confirm === null) setupDone = null
    property string claimDest: "public"        // "public" or "Private/<base58>"
    // Vt2 item 1: true while Vest itself moves the selection or the destination (a read, a tab
    // switch); only a change the person makes drops the last claim's result.
    property bool autoPick: false
    function pickQuietly(f) { autoPick = true; try { f() } finally { autoPick = false } }
    // R6-6: a new destination drops the last claim's result ("Nothing was sent." etc.).
    onClaimDestChanged: {
        if (autoPick) return
        if (resultAt === "claim") {
            say("")
            resultAt = ""
            resultFor = ""
        }
    }
    property bool sharingPrivate: false        // disconnecting + reconnecting to share a private account
    property string creatorWanted: ""          // 0.9.2: the "Paid from" account to keep across a re-share
    property var cancelLanded: null            // 0.9.2: {id, code, tx, line} until a read shows what the cancel refunded
    property int privateClaimGen: 0            // bumped on cancel, new private claim or disconnect
    property var seenFees: null                // fees read this session, for the Paying out form (Logic.rememberFee)
    property int publicFeeGen: 0               // bumped on cancel or new public claim fee quote
    property bool pendingResumeDone: false     // checked settings.pending_private_claim once
    property bool namesRequestResumeDone: false // checked settings.pending_names_request once
    property string lastSavedNamesRequest: ""  // last serialized pending_names_request saved to settings.json
    property var sheet: null                   // a step that can't be undone: {kind, schedule}
    property string resultLine: ""
    property string nextLine: ""               // what happens next, after a result
    property bool resultBad: false
    property bool resultMuted: false           // plain grey for user-cancelled / declined lines
    property bool resultSent: false            // true only for a send result (done, sent-waiting, send failure)
    property string resultAt: ""               // "" | "create" | "settings" | "claim" | "manage" | "import" | "transfer"
    property string resultFor: ""              // schedule id the result belongs to, or ""
    property string resultTx: ""               // full transaction hash for ResultLines Copy link
    property string lastTx: ""                 // last confirmed/submitted tx hash (for Technical details)
    property string lastTxFor: ""              // schedule id of lastTx
    property var pendingAction: null           // sent tx waiting for its block
    property var failedAction: null            // snapshot of last red failure, cleared on refresh if landed
    property bool resultOpenNames: false       // show "Open Names Wallet" beside a hidden send failure
    property string resultDetail: ""
    property string lastDetail: ""
    property bool loading: false
    property bool listPending: false  // found schedules being read (round 9 N2): no empty card meanwhile
    property bool listLoadedOnce: false // true once a `list` reply succeeded for the active connection
    property bool listStale: false    // true after a write until the next successful `list`
    property string listQuietLine: "" // small plain "Still loading your schedules…" on background timeout
    property int listRetryCount: 0
    property int userReadsInFlight: 0 // user-requested reads in flight: scan yields to them
    property int userReadSeq: 0       // monotonic id for in-flight user reads
    property var pendingUserReads: ({}) // id -> {id, method, startedAt, timeout, finish}
    property int tokenHoldingsGen: 0  // bumped on each `token_holdings` read so older replies drop
    property bool busy: false
    property string workingOn: ""
    property bool openingNames: false
    property bool justCreated: false
    property bool fromFull: false             // the From row shows the whole address
    property bool earlierFull: false          // Settings shows the earlier Vest's whole ids (vt1 item 4)
    property string copiedKey: ""             // vt2 item 5: the Copy link pressed last says "… copied"
    property var receipt: null                 // the last create's receipt (Logic.receiptOf input)
    onReceiptChanged: {
        copiedKey = ""
        if (receipt !== null) Qt.callLater(function() {
            if (!receiptCard.visible) return
            var top = column.y + receiptCard.y
            var bottom = top + receiptCard.height + 24
            if (bottom > page.contentY + page.height || top < page.contentY)
                page.contentY = Math.max(0, Math.min(top - 24, Math.max(0, page.contentHeight - page.height)))
        })
    }
    property var shownAddr: ({})               // which receipt rows show their full address
    property bool autoTabDone: false           // the first read picked Unvested when nothing is claimable
    property bool autoTabSwitching: false      // true while readChain performs the initial tab switch

    // ── Balance retry (when Names Wallet isn't ready with balances yet) ────────────
    property var balanceAccounts: []           // the granted accounts we are reading balances for
    property int balanceTries: 0               // tries made so far (1 initial + 3 retries = 4)
    property bool balanceFailed: false         // all tries failed: show "Balance not read · Refresh"
    property int balanceGen: 0                 // bumped on each fresh read or disconnect

    // ── Finding schedules on the chain (the module's `discover`) ───────────────────
    property var scan: null                    // the last discover answer
    property bool scanBusy: false              // a discover call is out (one at a time)
    property bool scanStarted: false
    property bool scanDone: false              // R6-8: a scan reached the chain's tip on this connection
    property bool scanDeferred: false          // Job M #1: a scan tick was paused by a user read or wallet write
    property bool pendingPollInFlight: false   // Job N #3: wallet_send_status / claim_private_status poll out
    property string pendingPollDueKind: ""     // Job N #3: "" | "send" | "private" waiting for its turn
    property string scanProblem: ""
    property var newFound: []                  // schedules a scan added: [{id, address, creator}]
    property bool scanFoundUnread: false       // a scan added schedules the list hasn't read yet
    property real scanReadAt: 0                // when a scan last made the list read again (ms)
    property int scanGen: 0                    // bumped on disconnect or network change to drop stale replies
    property var scanSeen: null                // 0.9.3: the last scan answer with block numbers (kept across a reconnect)
    property int connGen: 0                    // 0.9.3 (C1): bumped on disconnect; older reads are dropped
    property var grantedAccounts: []           // 0.9.3: what Names Wallet gave just now (Logic.grantedRows), for "Acting for"
    property bool accountsSent: false          // set_accounts finished for the current connection

    // ── Forms ───────────────────────────────────────────────────────────────────────
    property var tokenHoldings: []             // `token_holdings` rows (the network's token program)
    property var tokenHoldingsEarlier: []      // `token_holdings` `earlier`: each earlier deployment's, under its own token program
    property string tokenHoldingsProgram: ""   // `token_holdings` `token_program`: the one `tokenHoldings` are under
    property var addedTokens: []               // persisted added tokens from settings.json / token_holdings
    property var addTokenSheet: null           // {source, input, checking, plan, error, working}
    property bool tokenHoldingsLoading: false
    property string tokenHoldingsError: ""
    // The same error for the Paying out form: kept while a new read runs, so the form stays still.
    property string payHoldingsError: ""
    onTokenHoldingsErrorChanged: if (tokenHoldingsError !== "" || !tokenHoldingsLoading) payHoldingsError = tokenHoldingsError
    onTokenHoldingsLoadingChanged: if (!tokenHoldingsLoading) payHoldingsError = tokenHoldingsError
    property bool tokenHoldingsLoaded: false
    property var receiverDestCache: ({})       // Job M #2: "benB58:tokB58" -> authoritative token_setup_plan result
    property int receiverDestGen: 0            // bumped on signer change / refresh / write landing
    property string cCreator: ""
    onCCreatorChanged: clearCreateError()
    property string cAssetMode: "lez"          // "lez" | "holding" | "custom"
    onCAssetModeChanged: {
        clearCreateError(); clearCreateResult(); customTokenCheck = null
        // Vt1 item 5: back to a typed token: check what is still in the box again.
        if (cAssetMode === "custom" && customTokenField.text.trim() !== "") tokenCheckTimer.restart()
    }
    property string cTokenDef: ""              // definition base58 when cAssetMode === "holding"
    onCTokenDefChanged: { clearCreateError(); clearCreateResult() }
    property bool cSponsorOn: false            // pay beneficiary's claim fees from a LEZ float
    onCSponsorOnChanged: clearCreateError()
    property string cKind: "linear"
    onCKindChanged: { clearCreateError(); clearCreateResult() }
    property bool cCancelable: true
    property bool cTransferable: false
    property var cTranches: [""]
    // The tranches above are changed in place while typing (a new array would rebuild the fields
    // under the cursor, one character at a time); this count rebuilds them only on add and remove.
    property int trancheCount: 1
    property int trancheEdits: 0
    property var payee: null                   // the payout box, checked: {ok, text} or null
    property var transferTo: null              // the transfer box, checked: {ok, text} or null

    // ── Derived ─────────────────────────────────────────────────────────────────────
    readonly property bool canReadChain: chainOpen || hasSigner
    readonly property real currentScanTip: (scan && scan.tip) ? Number(scan.tip) : ((scanSeen && scanSeen.tip) ? Number(scanSeen.tip) : 0)
    readonly property bool pendingActionResultVisible: pendingAction !== null && !!pendingAction.tx
        && resultTx === String(pendingAction.tx) && resultLine !== ""
        && ((resultAt === "claim" && receiving && selected !== null && (resultFor === "" || String(selected.id) === resultFor))
            || (resultAt === "transfer" && receiving && canWrite && selected !== null && selected.transferable && !Logic.isClosed(selected) && (resultFor === "" || String(selected.id) === resultFor))
            || (resultAt === "create" && tab === "pay" && connected)
            || (resultAt === "manage" && tab === "pay" && connected)
            || (resultAt === "settings" && tab === "settings"))
    readonly property string pendingSendRefusalText: Logic.pendingSendRefusal({
        walletSendJob: root.walletSendJob,
        walletPrivateJob: root.walletPrivateJob,
        pendingAction: root.pendingAction,
        claimRequest: root.claimRequest,
        writeRequest: root.writeRequest
    })
    readonly property bool pendingSendBlocked: root.pendingSendRefusalText !== ""
    readonly property var pendingClaimState: ({
        walletSendJob: root.walletSendJob,
        walletPrivateJob: root.walletPrivateJob,
        pendingAction: root.pendingAction,
        detachedSends: root.detachedWalletSends.concat(root.detachedNamesActions),
        claimRequest: root.claimRequest,
        confirm: root.confirm,
        scanTip: root.currentScanTip
    })
    readonly property var recipientSchedules: Logic.visibleRecipientSchedules(schedules, hasSigner, accountsLoaded, pendingClaimState)
    readonly property var claimableSchedules: Logic.visibleSchedules(schedules, "claimable", hasSigner, accountsLoaded, pendingClaimState)
    readonly property var unvestedSchedules: Logic.visibleSchedules(schedules, "unvested", hasSigner, accountsLoaded, pendingClaimState)
    readonly property var closedSchedules: Logic.visibleSchedules(schedules, "closed", hasSigner, accountsLoaded, pendingClaimState)
    readonly property bool receiving: tab === "claimable" || tab === "unvested"
    onReceivingChanged: if (receiving && hasSigner && selected) ensureReceiverDest(selected, false)
    // The schedules of the menu entry on screen; the detail shows the chosen one (or the first).
    readonly property var shownSchedules: tab === "claimable" ? claimableSchedules
        : tab === "unvested" ? unvestedSchedules.concat(closedSchedules) : []
    readonly property var menu: Logic.visibleMenuItems(schedules, hasSigner, accountsLoaded, pendingClaimState)
    // A wide window has the menu on the left; a narrow one has it as a row at the top.
    readonly property bool wide: width >= 860
    readonly property bool menuShown: chainOpen || hasSigner
    readonly property string scanText: Logic.scanStatusLine(scan, scanSeen, scanBusy, scanDone)
    readonly property string earlierScanText: Logic.earlierScanStatusLine(scan, scanSeen, scanDone)
    // R6-8: Claimable or Unvested is empty but the first scan still runs: say so, not "nothing".
    readonly property bool receiveScanWaiting: receiving && chainOpen && !scanDone
        && (tab === "claimable" ? claimableSchedules.length === 0 : unvestedSchedules.length === 0 && closedSchedules.length === 0)
    readonly property var activeSignerAccounts: activeSigner === "names" && grantedAccounts.length ? grantedAccounts : accounts
    readonly property string actingForText: hasSigner ? Logic.actingForLine(
        activeSigner === "names" && grantedAccounts.length ? grantedAccounts : accounts,
        names,
        cCreator ? [cCreator] : []
    ) : ""
    readonly property string newText: hasSigner ? Logic.newLine(Logic.pruneNewFound(newFound, schedules, hasSigner, activeSignerAccounts), names) : ""
    readonly property bool chainLinesShown: chainOpen && (scanProblem !== "" || listQuietLine !== "" || (!receiveScanWaiting && (scanText !== "" || earlierScanText !== "")))
    readonly property string hiddenSchedulesText: Logic.hiddenSchedulesLine(hiddenSchedules, skippedNonCanonical)
    readonly property bool tokenProgramLocked: Logic.tokenProgramLocked(info)
    readonly property var mySchedules: Logic.visibleMySchedules(schedules, hasSigner, accountsLoaded, pendingClaimState)
    readonly property var selected: Logic.resolveSelectedSchedule(shownSchedules, recipientSchedules, recipientId, resultAt, resultFor, hasSigner)
    onSelectedChanged: if (selected && hasSigner && receiving) ensureReceiverDest(selected, false)
    readonly property var publicAccounts: accounts.filter(function(a) { return !a["private"] })
    readonly property var privateAccountList: Logic.privateAccounts(accounts)
    // One account per token: "What to pay" lists tokens across all wallet accounts + added tokens.
    readonly property var payTokens: Logic.payTokenChoices(tokenHoldings, addedTokens, activeSigner)
    readonly property var creatorHoldings: Logic.holdingsForAccount(tokenHoldings, cCreator)
    readonly property var selectedPayToken: cAssetMode === "holding"
        ? Logic.findHolding(payTokens, cTokenDef)
        : (cAssetMode === "custom" ? Logic.findHolding(payTokens, customTokenField.text) : null)
    readonly property var selectedHolding: selectedPayToken && selectedPayToken.hasHolding ? selectedPayToken : null
    readonly property bool isTokenCreate: cAssetMode !== "lez"
    // Paying out a token: the paying account IS that token's own account (no account picker).
    readonly property var tokenPayerAccount: isTokenCreate ? Logic.tokenCreateAccount(selectedPayToken, publicAccounts) : null
    readonly property string activeTokenDef: cAssetMode === "holding"
        ? cTokenDef
        : (cAssetMode === "custom" ? customTokenField.text.trim() : "LEZ")
    // Vest 0.10.3: the token Create pays, with its decimals: from the selected/added token, else
    // the typed address's check (null until that has answered; Create waits for it).
    readonly property var activeToken: isTokenCreate ? Logic.createTokenInfo(selectedPayToken || selectedHolding, customTokenCheck, customTokenField.text) : null
    readonly property string activeTokenUnit: isTokenCreate ? Logic.tokenUnit(activeToken) : "LEZ"
    readonly property int activeTokenDecimals: activeToken ? activeToken.decimals : 0
    readonly property bool ataConfigured: info && info.network ? !!info.network.ata_program : true
    readonly property var payTokenStatus: isTokenCreate && selectedPayToken
        ? Logic.tokenPayerStatus(selectedPayToken, activeSigner, "", [], tokenPayerAccount, Logic.sponsorDepositBase(cSponsorOn, sponsorDepositField.text, nativeDecimals), nativeDecimals, tokenHoldingsLoaded)
        : null
    // A LEZ schedule on the form: its fees, the amount typed ("" while empty or invalid) and the payer.
    readonly property var lezFees: isTokenCreate ? null : Logic.lezScheduleFees(cKind, info ? info.network : null, seenFees)
    readonly property string typedLez: (trancheEdits, isTokenCreate ? "" : Logic.typedLezAmount(cKind, amountField.text, cTranches, nativeDecimals))
    readonly property var lezPayer: isTokenCreate ? null : findById(publicAccounts, cCreator)
    readonly property bool privateSupported: isWalletSigner() ? true : Logic.privateClaimSupported(wallet.features)
    readonly property bool privateReady: isWalletSigner() ? privateAccountList.length > 0 : Logic.privateClaimReady(wallet.features, accounts)
    readonly property string networkName: info && info.network && info.network.name ? info.network.name : ""
    readonly property int nativeDecimals: info && info.settings && info.settings.decimals !== null && info.settings.decimals !== undefined
        ? Number(info.settings.decimals)
        : (info && info.network && info.network.native_decimals !== null && info.network.native_decimals !== undefined
            ? Number(info.network.native_decimals) : Logic.DECIMALS)
    readonly property string firstAccount: accounts.length ? accounts[0].base58 : ""
    readonly property bool guideDone: info !== null && firstAccount !== ""
        && ((info.settings || {}).guide_done || []).indexOf(firstAccount) >= 0
    // C1: the steps card holds Connect when Names Wallet is available; in read-only/wallet-folder
    // modes the compact signer banner handles signer choice instead.
    readonly property bool showGuide: Logic.guideShown(guideOpen, connected, guideDone, tab)
        && !walletFolderMode
        && ["missing", "none", "choose", "unsupported", "otherZone"].indexOf(namesState) < 0
    readonly property var banner: Logic.signerBanner({
        hasSigner: hasSigner,
        walletFolderLocked: walletFolderLocked,
        walletDir: info && info.settings ? info.settings.wallet_dir : "",
        namesState: namesState,
        networkName: networkName,
        chainOpen: chainOpen
    })
    // One account per token: public token claims automatically go to the receiver's account for
    // that token (no public-account destination picker); private claims keep their private choice.
    // Vt1 item 1: an earlier schedule's holdings are its own token program's (null: not known yet).
    readonly property var selectedHoldings: Logic.holdingsForSchedule(selected, tokenHoldings, tokenHoldingsEarlier, tokenHoldingsLoaded, tokenHoldingsProgram)
    readonly property bool isTokenSelected: !!(selected && !Logic.isNative(selected.token))
    readonly property var selectedDestPlan: (hasSigner && isTokenSelected && !Logic.isEarlier(selected))
        ? (receiverDestCache[Logic.receiverDestKey(selected)] || null) : null
    readonly property string selectedDestAccountHint: (selected && isTokenSelected)
        ? ((setupDone && String(setupDone.id) === String(selected.id) && setupDone.account)
            ? setupDone.account
            : (selectedDestPlan && selectedDestPlan.account ? selectedDestPlan.account : ""))
        : ""
    readonly property var effectiveSelectedHoldings: Logic.holdingsWithDestPlan(selected, selectedHoldings, selectedDestPlan)
    readonly property bool effectiveSelectedLoaded: Logic.isDestPlanLoaded(selected, selectedDestPlan, selectedHoldings !== null)
    readonly property string effectiveSelectedError: Logic.destPlanError(selected, selectedDestPlan, tokenHoldingsError)
    readonly property var receiverToken: isTokenSelected
        ? Logic.receiverTokenStatus(selected, effectiveSelectedHoldings, effectiveSelectedLoaded, addedTokens, activeSigner, publicTokenClaimBlocked, names, ataConfigured, walletSendJob, effectiveSelectedError)
        : null
    readonly property var otherDestinations: (isWalletSigner() || isTokenSelected) ? [] : Logic.claimDestinations(selected, accounts, selectedHoldings || [], selectedHoldings !== null, publicTokenClaimBlocked, names)
    readonly property string slotTakenText: isTokenSelected && !isWalletSigner() ? Logic.slotTakenLine(selected, selectedHoldings || [], ataConfigured) : ""
    readonly property bool destChoicesShown: hasSigner && (privateReady || otherDestinations.length > 0)
    readonly property var chosenOther: claimDest.indexOf("Public/") === 0
        ? (otherDestinations.filter(function(d) { return d.id === claimDest })[0] || null) : null
    readonly property bool claimDestUsable: hasSigner && (claimDest === "public"
        ? (isTokenSelected ? !!(receiverToken && receiverToken.ready) : !(publicTokenClaimBlocked || slotTakenText !== ""))
        : claimDest.indexOf("Public/") === 0 ? !!(chosenOther && chosenOther.usable) : true)
    // C11: Create's grey look and whether it takes a press are the same test.
    readonly property bool createAllowed: isWalletSigner()
        ? Logic.createAllowed(true, "", cAssetMode, Logic.tokenCheckProblem(customTokenCheck, customTokenField.text))
            && !(isTokenCreate && payTokenStatus && payTokenStatus.checking)
        : (activeSigner === "names"
            ? Logic.createAllowed(namesCanCall, Logic.tokenWriteProblem(wallet.features, isTokenCreate, "create"),
                cAssetMode, Logic.tokenCheckProblem(customTokenCheck, customTokenField.text))
            : false)
    readonly property int receiveAt: Logic.receiveStep({ connected: connected, schedules: recipientSchedules.length > 0,
        claimable: !!(selected && Logic.above(selected.claimable || "0", "0")), approving: claimRequest !== null || walletPrivateJob !== null || (walletSendJob !== null && walletSendJob.kind === "claim") })
    readonly property int payAt: Logic.payStep({ connected: connected, justCreated: justCreated, manages: mySchedules.length > 0 })

    function viewTime() { return root.effectiveTime > 0 ? root.effectiveTime : root.tick }
    // Vt1 item 9: the time "in 45 s" counts down with between blocks (amounts stay on viewTime).
    function countdownNow() { return Logic.countdownTime(root.effectiveTime, root.effectiveTimeAt, root.tick) }
    // The chain's time from a read; the countdown's anchor moves only when that time does, so a
    // read between blocks doesn't put "in 37 s" back to "in 45 s".
    function setChainTime(t) {
        if (Number(t) === Number(effectiveTime)) return
        effectiveTime = t
        effectiveTimeAt = Date.now()
    }

    // Vt2 item 2: while a schedule on screen still unlocks at a date, and Vest is open and visible,
    // the chain's time is read every minute (the countdown runs at most 5 min past a read).
    readonly property var timedSchedules: tab === "pay" ? mySchedules : shownSchedules
    readonly property bool appShown: root.visible && Qt.application.state !== Qt.ApplicationHidden
        && Qt.application.state !== Qt.ApplicationSuspended
    readonly property bool clockWanted: chainOpen && appShown && Logic.anyUnlocking(timedSchedules, viewTime())
    property real clockReadAt: 0               // this computer's time of the last `now` asked
    onClockWantedChanged: if (clockWanted && Date.now() - clockReadAt > 30000) readClock(true)
    Timer { id: clockTimer; interval: 60000; repeat: true; running: root.clockWanted; onTriggered: root.readClock(true) }

    /// The chain's time (`now`). `refresh`: when it passed a dated moment of a schedule on screen,
    /// read the schedules again (readChain asks with false: its own list follows).
    function readClock(refresh) {
        var gen = connGen
        var before = effectiveTime
        clockReadAt = Date.now()
        call("now", [], function(n) {
            if (!n.ok || !Logic.listAnswerCurrent(gen, root.connGen, root.canReadChain, root.loading, n)) return
            setChainTime(n.time)
            if (refresh && Logic.unlockPassed(root.timedSchedules, before, n.time)) readChain()
        })
    }

    function findById(list, id) {
        for (var i = 0; i < list.length; i++) if (String(list[i].id) === String(id)) return list[i]
        return null
    }

    // ── The vesting module ─────────────────────────────────────────────────────────

    function expireStaleUserReads(nowMs) {
        var expired = Logic.expiredUserReadIds(pendingUserReads, nowMs, Logic.USER_READ_TIMEOUT_MS)
        for (var i = 0; i < expired.length; i++) {
            var entry = pendingUserReads[expired[i]]
            if (entry && entry.finish) entry.finish()
        }
    }
    Timer {
        id: userReadTimeoutTimer
        interval: 1000
        repeat: true
        running: root.userReadsInFlight > 0
        onTriggered: root.expireStaleUserReads(Date.now())
    }

    /// One call of the vesting module; every argument is a string (Basecamp's call checker
    /// refuses a QML number for an integer parameter).
    function call(method, args, done, patience) {
        if (!bridgeReady) {
            done({ ok: false, error: "This app runs inside Basecamp, with the Vest module installed." })
            return
        }
        var tracksUserRead = Logic.isUserReadMethod(method)
        var readKey = ""
        var settled = false
        var callPatience = tracksUserRead
            ? Math.min(patience || Logic.USER_READ_TIMEOUT_MS, Logic.USER_READ_TIMEOUT_MS)
            : (patience || 60000)
        var finish = function(r) {
            if (settled) return
            settled = true
            if (readKey !== "") delete pendingUserReads[readKey]
            if (tracksUserRead) userReadsInFlight = Math.max(0, userReadsInFlight - 1)
            if (!r.ok && r.detail) root.lastDetail = String(r.detail)
            if (tracksUserRead && !r.ok && Logic.isUserReadTimeoutError(r)) {
                r = Object.assign({}, r, { timeout: true, error: Logic.USER_READ_TIMEOUT_LINE })
            }
            done(r)
            if (tracksUserRead) runNextBackgroundTurn()
        }
        if (tracksUserRead) {
            userReadsInFlight += 1
            userReadSeq += 1
            readKey = String(userReadSeq)
            pendingUserReads[readKey] = {
                id: readKey,
                method: method,
                startedAt: Date.now(),
                timeout: callPatience,
                finish: function() {
                    finish({ ok: false, timeout: true, unclear: true, error: Logic.USER_READ_TIMEOUT_LINE })
                }
            }
        }
        var settle = function(raw) { finish(Logic.reply(raw)) }
        if (logos.callModuleAsync)
            logos.callModuleAsync("vesting", method, args, settle, callPatience)
        else
            Qt.callLater(function() {
                try { settle(logos.callModule("vesting", method, args)) }
                catch (error) { finish({ ok: false, error: String(error.message || error) }) }
            })
    }

    /// Scroll the schedule detail card into the visible viewport when the user picks a row.
    function scrollDetailIntoView() {
        if (!receiveDetailCard || !receiveDetailCard.visible) return
        var pos = receiveDetailCard.mapToItem(column, 0, 0)
        var top = column.y + pos.y
        var bottom = top + receiveDetailCard.height
        var target = Logic.scrollDetailTargetY(top, bottom, page.contentY, page.height, page.contentHeight)
        if (target !== null) page.contentY = target
        receiveDetailCard.syncAnchor()
    }

    /// Select a schedule row on Claimable / Unvested / Finished and scroll its detail into view.
    function selectRecipientRow(id) {
        recipientId = id
        if (!claimRequest) confirm = null
        Qt.callLater(root.scrollDetailIntoView)
    }

    /// Scroll the active result line into the visible viewport when a send or action finishes.
    function scrollResultIntoView() {
        var candidates = [claimResultLines, transferResultLines, importResultLines, createResultLines, settingsResultLines, pageResultLines]
        for (var i = 0; i < candidates.length; i++) {
            var item = candidates[i]
            if (!item || !item.visible) continue
            var pos = item.mapToItem(column, 0, 0)
            var top = column.y + pos.y
            var bottom = top + item.height
            var target = Logic.scrollTargetY(top, bottom, page.contentY, page.height, page.contentHeight)
            if (target !== null) page.contentY = target
            return
        }
    }

    // ── Names Wallet (the Names Wallet SDK: busy retry, one timer per wait, states) ──

    /// Ask Basecamp's `package_manager` which packages are installed so missing Names Wallet is
    /// known in milliseconds with zero retries against an uninstalled `names` module.
    property var pkgProbeDone: null
    function probeInstalledPackages(done) {
        var finish = done || function() {}
        if (!bridgeReady || pkgManagerUnavailable) { finish(namesInstallState); return }
        var settled = false
        var resolve = function(raw) {
            if (settled) return
            settled = true
            namesPkgTimer.stop()
            pkgProbeDone = null
            var parsed = Logic.parseInstalledPackages(raw)
            if (parsed.known) {
                wallet.installedPackages = parsed.packages
                namesInstallState = parsed.hasWallet ? "installed" : "not_installed"
                if (!parsed.hasWallet && wallet.current !== null) wallet.forgetWallet()
            } else {
                pkgManagerUnavailable = true
            }
            finish(namesInstallState)
        }
        pkgProbeDone = function() { resolve("") }
        namesPkgTimer.interval = Logic.NAMES_PKG_TIMEOUT_MS
        namesPkgTimer.restart()
        if (logos.callModuleAsync) {
            logos.callModuleAsync("package_manager", "getInstalledPackages", [], resolve, Logic.NAMES_PKG_TIMEOUT_MS)
        } else {
            Qt.callLater(function() {
                var raw = ""
                try { raw = logos.callModule("package_manager", "getInstalledPackages", []) } catch (error) { raw = "" }
                resolve(raw)
            })
        }
    }
    Timer { id: namesPkgTimer; repeat: false; onTriggered: if (root.pkgProbeDone) root.pkgProbeDone() }

    /// Where Names Wallet stands (installed and open, on our network, which accounts it gave),
    /// then the vesting module is told the accounts and the chain is read.
    function readNames() {
        stopBalanceRetry()
        namesCheckTimer.stop()
        namesProbeGen += 1
        var pGen = namesProbeGen
        wallet.resetProbe()
        namesCheckPending = true
        namesSlowTimer.restart()
        probeInstalledPackages(function(installState) {
            if (pGen !== root.namesProbeGen) return
            namesCheckTimer.interval = installState === "installed" ? Logic.NAMES_SLOW_TIMEOUT_MS : Logic.NAMES_PROBE_TIMEOUT_MS
            namesCheckTimer.restart()
            wallet.check({ chain: info && info.network ? info.network.chain_id : "" }, function(w) {
                if (pGen !== root.namesProbeGen) return
                namesCheckTimer.stop()
                namesCheckPending = false
                namesSlowTimer.stop()
                if (w.state === "none" || (w.state === "missing" && root.namesInstallState === "unknown"))
                    root.namesInstallState = "not_installed"
                else if (w.state === "connected" || w.state === "disconnected" || w.state === "asking" || w.state === "otherZone" || w.state === "unsupported")
                    root.namesInstallState = "installed"
                if (w.state !== "connected" || root.zoneMismatch) {
                    // Read-only chain view still lists and opens schedules without a wallet.
                    // Already opened by namesSlowTimer while Names Wallet was slow to answer: once is enough.
                    if (earlyChainRead && chainOpen && listLoadedOnce) { earlyChainRead = false; return }
                    earlyChainRead = false
                    readChain()
                    return
                }
                earlyChainRead = false
                namesAccountsRead(w.accounts)
                maybeResumePrivateClaim()
                maybeResumeNamesRequest()
            })
        })
    }
    Timer {
        id: namesCheckTimer; repeat: false
        onTriggered: {
            if (!root.namesCheckPending) return
            root.namesProbeGen += 1
            wallet.cancelProbe()
            root.namesCheckPending = false
            namesSlowTimer.stop()
            if (root.namesInstallState === "unknown") root.namesInstallState = "not_installed"
            if (root.earlyChainRead && root.chainOpen && root.listLoadedOnce) { root.earlyChainRead = false; return }
            root.earlyChainRead = false
            root.readChain()
        }
    }

    // Vest 0.11.0: with Names Wallet not installed its check takes minutes to give up. The
    // read-only chain view doesn't wait for it: after 3 s without an answer the chain is read.
    property bool namesCheckPending: false
    property bool earlyChainRead: false
    Timer {
        id: namesSlowTimer; interval: 3000; repeat: false
        onTriggered: if (root.namesCheckPending && (!root.chainOpen || root.walletSwitchPending)) { root.earlyChainRead = true; root.readChain(true) }
    }

    function stopBalanceRetry() {
        balanceRetryTimer.stop()
        balanceGen += 1
        balanceTries = 0
        balanceFailed = false
        balanceAccounts = []
    }

    function syncSelectedToken() {
        if (cAssetMode === "holding" && !Logic.findHolding(Logic.payTokenChoices(tokenHoldings, addedTokens, activeSigner), cTokenDef)) {
            cAssetMode = "lez"
            cTokenDef = ""
        }
    }

    function openAddToken(source, prefillDef) {
        var pre = String(prefillDef || "").trim()
        addTokenSheet = {
            source: source || "settings",
            input: pre,
            checking: false,
            checkStartedAt: 0,
            plan: null,
            error: "",
            fallbackLine: "",
            working: false
        }
        if (pre !== "") checkAddToken(pre)
    }

    function closeAddToken() {
        var wasRunning = walletSendJob !== null && walletSendJob.kind === "add_token"
        addTokenSheet = null
        if (resultBad) say("")
        if (wasRunning) readChain(true)
    }

    function checkAddToken(defText) {
        if (!addTokenSheet) return
        var t = String(defText !== undefined ? defText : addTokenSheet.input).trim()
        var prob = Logic.tokenAddressProblem(t)
        if (prob !== "") {
            addTokenSheet = Object.assign({}, addTokenSheet, { input: t, checking: false, checkStartedAt: 0, plan: null, error: prob })
            return
        }
        addTokenSheet = Object.assign({}, addTokenSheet, { input: t, checking: true, checkStartedAt: Date.now(), plan: null, error: "" })
        call("token_setup_plan", [JSON.stringify({ definition: t, simulate: true })], function(r) {
            if (!addTokenSheet || addTokenSheet.input !== t) return
            if (!r.ok) {
                addTokenSheet = Object.assign({}, addTokenSheet, { checking: false, checkStartedAt: 0, plan: null, error: r.error || "Couldn't check this token." })
                return
            }
            addTokenSheet = Object.assign({}, addTokenSheet, { checking: false, checkStartedAt: 0, plan: r, error: "" })
        }, 120000)
    }

    function confirmAddToken() {
        if (!addTokenSheet) return
        var sheetNow = addTokenSheet
        if (!sheetNow.plan) { checkAddToken(sheetNow.input); return }
        var plan = sheetNow.plan
        var label = Logic.tokenInfo(plan).name || Logic.short(plan.definition || "")
        if (plan.ready === true) {
            addTokenSheet = Object.assign({}, sheetNow, { working: true, error: "" })
            call("add_token", [plan.definition], function(r) {
                if (!r.ok && !r.duplicate) {
                    if (addTokenSheet) addTokenSheet = Object.assign({}, addTokenSheet, { working: false, error: r.error || "Couldn't add token." })
                    return
                }
                if (r.ok && Array.isArray(r.added_tokens)) addedTokens = r.added_tokens
                var src = sheetNow.source
                addTokenSheet = null
                resultAt = src === "pay" ? "create" : (src === "receive" ? "claim" : "settings")
                resultFor = src === "receive" && selected ? String(selected.id) : ""
                say(label + " is ready on " + Logic.short(plan.account || "") + ".")
                if (src === "pay") {
                    cAssetMode = "holding"
                    cTokenDef = plan.definition
                }
                readTokenHoldings()
            }, 30000)
            return
        }
        if (!isWalletSigner()) {
            if (!hasSigner) return
            if (!plan.setup || !Logic.namesReachesTokens(wallet.features)) {
                addTokenSheet = Object.assign({}, sheetNow, {
                    working: false,
                    error: "",
                    fallbackLine: Logic.namesAtaFallbackLine(label, plan.definition)
                })
                return
            }
            addTokenSheet = Object.assign({}, sheetNow, { working: true, error: "", fallbackLine: "", namesRequest: null })
            var preferSigner = plan.owner ? ("Public/" + plan.owner) : ""
            var addTokMeta = { source: sheetNow.source, definition: plan.definition, label: label, account: plan.account || "" }
            wallet.proposeCall(plan.setup.program, plan.setup.accounts_json, plan.setup.instruction_hex, plan.setup.summary || ("Set up your " + label + " account"), {
                sent: function(v, watch) {
                    root.writeWatch = watch
                    savePendingNamesRequest("add_token", v, addTokMeta)
                    if (root.addTokenSheet) root.addTokenSheet = Object.assign({}, root.addTokenSheet, { working: true, namesRequest: v })
                },
                update: function(v) {
                    savePendingNamesRequest("add_token", v, addTokMeta)
                    if (root.addTokenSheet) root.addTokenSheet = Object.assign({}, root.addTokenSheet, { working: true, namesRequest: v })
                },
                done: function(v) {
                    root.writeWatch = null
                    var tx = Logic.requestTx(v)
                    var finishAddToken = function() {
                        call("add_token", [plan.definition], function(r) {
                            if (r && r.ok && Array.isArray(r.added_tokens)) addedTokens = r.added_tokens
                            var src = sheetNow.source
                            addTokenSheet = null
                            resultAt = src === "pay" ? "create" : (src === "receive" ? "claim" : "settings")
                            resultFor = src === "receive" && selected ? String(selected.id) : ""
                            say("Set up " + label + (plan.account ? " at " + Logic.short(plan.account) : "") + (tx ? " · transaction " + Logic.short(tx) : "") + ".", false, "", false, tx, true)
                            if (src === "pay") {
                                cAssetMode = "holding"
                                cTokenDef = plan.definition
                            }
                            readTokenHoldings()
                        }, 30000)
                    }
                    if ((v.state === "done" || Logic.isSentWaiting(v)) && tx !== "") {
                        addTokenSheet = null
                        var addTargetAt = sheetNow.source === "pay" ? "create" : (sheetNow.source === "receive" ? "claim" : "settings")
                        var addTargetFor = sheetNow.source === "receive" && selected ? String(selected.id) : ""
                        resultAt = addTargetAt
                        resultFor = addTargetFor
                        var addWaitNext = "Once it is final (6 blocks), your fixed " + label + " account is ready."
                        say(Logic.sentWaitingLine({ tx: tx }), false, addWaitNext, false, tx, true)
                        startPendingPoll({ kind: "add_token", scheduleId: addTargetFor, at: addTargetAt, tx: tx, nextWaiting: addWaitNext, source: sheetNow.source, definition: plan.definition, label: label, account: plan.account || "", onFinal: finishAddToken })
                    } else if (v.state === "done") {
                        clearPendingNamesRequest()
                        finishAddToken()
                    } else if (Logic.isSentWaiting(v)) {
                        clearPendingNamesRequest()
                        addTokenSheet = null
                        resultAt = sheetNow.source === "pay" ? "create" : (sheetNow.source === "receive" ? "claim" : "settings")
                        say(Logic.sentWaitingLine(v), false, "Once it has landed, your fixed " + label + " account is ready.", false, tx, true)
                    } else {
                        clearPendingNamesRequest()
                        if (addTokenSheet) {
                            addTokenSheet = Object.assign({}, addTokenSheet, {
                                working: false,
                                error: Logic.sendFailedLine(v, "setting up your " + label + " account"),
                                fallbackLine: Logic.isSendFailure(v) ? Logic.namesAtaFallbackLine(label, plan.definition) : ""
                            })
                        }
                    }
                },
                failed: function(e) {
                    root.writeWatch = null
                    clearPendingNamesRequest()
                    var m = Logic.namesCallError(e && e.error)
                    lastDetail = m.detail
                    if (addTokenSheet) {
                        addTokenSheet = Object.assign({}, addTokenSheet, {
                            working: false,
                            error: "",
                            fallbackLine: Logic.namesAtaFallbackLine(label, plan.definition)
                        })
                    }
                }
            }, Logic.callOptions(preferSigner))
            return
        }
        if (plan.covered === false) return
        var src = sheetNow.source
        startWalletSend("add_token", { definition: plan.definition }, {
            workingOn: "add_token",
            resultAt: src === "pay" ? "create" : (src === "receive" ? "claim" : "settings"),
            resultFor: src === "receive" && selected ? String(selected.id) : "",
            scheduleId: "",
            signer: plan.fee_payer || plan.owner || "",
            definition: plan.definition,
            owner: plan.owner || "",
            account: plan.account || "",
            tokenLabel: label,
            fallbackError: "Couldn't set up " + label + ".",
            onDone: function(r) {
                var acct = r.account ? Logic.short(r.account) : ""
                var tx = (r.tx && r.tx.hash ? String(r.tx.hash) : "") || (r.tx_hash ? String(r.tx_hash) : "")
                addTokenSheet = null
                say("Set up " + label + (acct ? " at " + acct : "") + (tx ? " · transaction " + Logic.short(tx) : "") + ".", false,
                    src === "receive" ? "You can now press Check claim to receive your tokens." : "", false, tx, true)
                if (src === "pay" && r.definition) {
                    cAssetMode = "holding"
                    cTokenDef = r.definition
                }
            },
            onFailed: function(r) {
                var rawErr = (r && r.error) || "Couldn't set up " + label + "."
                var parsedPending = Logic.parseAlreadyPendingError(rawErr, (r && r.pending_account) || plan.fee_payer || plan.owner || "")
                if ((r && r.already_pending === true) || parsedPending) {
                    var waitMsg = parsedPending ? parsedPending.message : Logic.mapAlreadyPendingError(rawErr, plan.fee_payer || plan.owner || "")
                    if (addTokenSheet) addTokenSheet = Object.assign({}, addTokenSheet, { working: false, error: "" })
                    say(waitMsg, false)
                    return
                }
                if (addTokenSheet) addTokenSheet = Object.assign({}, addTokenSheet, { working: false, error: rawErr })
                say(rawErr, true, "", false, "", true)
            }
        })
    }

    function removeAddedToken(defB58) {
        if (walletSendJob !== null && walletSendJob.kind === "add_token") return
        call("remove_token", [defB58], function(r) {
            resultAt = "settings"
            resultFor = ""
            if (!r.ok) { say(r.error || "Couldn't remove token.", true); return }
            if (Array.isArray(r.added_tokens)) addedTokens = r.added_tokens
            say("Removed token from this list.")
            syncSelectedToken()
            readTokenHoldings()
        }, 30000)
    }

    function selectCreator(id) {
        cCreator = id
        syncSelectedToken()
    }

    function applyWalletAccounts(list) {
        accounts = Logic.stabilizeAccountOrder(accounts, list || [])
        accountsLoaded = true
        accountsRetryCount = 0
        accountsRetryTimer.stop()
        if (schedules.length > 0 && accounts.length > 0)
            schedules = Logic.relabelSchedulesForWallet(schedules, accounts)
        // "Paid from" must be an account the active signer holds now.
        if (!findById(publicAccounts, cCreator))
            cCreator = creatorWanted !== "" && findById(publicAccounts, creatorWanted) ? creatorWanted : (publicAccounts.length ? publicAccounts[0].id : "")
        if (accounts.length) creatorWanted = ""
        syncSelectedToken()
        if (!Logic.destinationKept(claimDest, publicAccounts, privateAccountList.map(Logic.privateAccountId)))
            pickQuietly(function() { claimDest = "public" })
        Qt.callLater(root.pickWorkingDest)
    }

    function readAccounts() {
        if (!hasSigner) { accounts = []; accountsLoaded = false; accountsRetryCount = 0; accountsRetryTimer.stop(); return }
        var gen = connGen
        call("accounts", [], function(a) {
            // C1: an answer from before a disconnect must not bring the old accounts back.
            if (!Logic.answerCurrent(gen, root.connGen, root.hasSigner)) return
            if (!a.ok) {
                if (root.walletFolderOpen && !root.accountsLoaded) {
                    root.accountsRetryCount += 1
                    accountsRetryTimer.interval = Math.min(15000, 3000 * root.accountsRetryCount)
                    accountsRetryTimer.restart()
                }
                return
            }
            applyWalletAccounts(a.accounts || [])
        })
    }
    Timer { id: accountsRetryTimer; repeat: false; onTriggered: root.readAccounts() }

    /// 0.9.3: when the beneficiary's own account holds another token (it can't receive this
    /// schedule's), choose a destination that works, if there is one; never over a choice made.
    function pickWorkingDest() {
        // Another account chosen for an earlier schedule that can't take this one's token: back
        // to the default, then pick again.
        if (claimDest.indexOf("Public/") === 0 && confirm === null && !(chosenOther && chosenOther.usable)) pickQuietly(function() { claimDest = "public" })
        if (claimDest !== "public" || confirm !== null || !selected || slotTakenText === "") return
        var pick = Logic.workingDestination(otherDestinations, privateReady ? privateAccountList.map(Logic.privateAccountId) : [])
        if (pick !== "") pickQuietly(function() { claimDest = pick })
    }

    function readTokenHoldings() {
        if (!hasSigner) {
            tokenHoldings = []
            tokenHoldingsEarlier = []
            tokenHoldingsLoading = false
            tokenHoldingsError = ""
            tokenHoldingsLoaded = false
            return
        }
        tokenHoldingsLoading = true
        tokenHoldingsError = ""
        var gen = connGen
        tokenHoldingsGen += 1
        var hGen = tokenHoldingsGen
        call("token_holdings", [], function(r) {
            if (!Logic.answerCurrent(gen, root.connGen, root.hasSigner) || !Logic.holdingsRefreshCurrent(hGen, root.tokenHoldingsGen, gen, root.connGen, root.hasSigner)) return
            tokenHoldingsLoading = false
            if (!r.ok) {
                tokenHoldingsError = r.error || "Couldn't read token holdings."
                return
            }
            tokenHoldingsLoaded = true
            tokenHoldings = r.holdings || []
            tokenHoldingsEarlier = r.earlier || []
            tokenHoldingsProgram = r.token_program || ""
            receiverDestCache = Logic.syncDestCacheFromHoldings(receiverDestCache, tokenHoldings)
            if (Array.isArray(r.added_tokens)) addedTokens = r.added_tokens
            syncSelectedToken()
            Qt.callLater(root.pickWorkingDest)
            if (confirm !== null && confirm.needsAtaSetup && confirm.walletSigner && walletSendJob === null && confirm.ataAccount) {
                var ataFound = tokenHoldings.some(function(h) {
                    return h && (h.account_base58 === confirm.ataAccount || Logic.base58Of(h.account || "") === confirm.ataAccount)
                })
                if (ataFound) Qt.callLater(root.recheckOpenAtaSheet)
            }
        }, 60000)
    }

    function invalidateReceiverDest(recheck) {
        receiverDestGen += 1
        receiverDestCache = ({})
        if (recheck && hasSigner && receiving && selected && !Logic.isNative(selected.token) && !Logic.isEarlier(selected))
            ensureReceiverDest(selected, true)
    }

    function ensureReceiverDest(s, force) {
        if (!hasSigner || !s || Logic.isNative(s.token) || Logic.isEarlier(s)) return
        var key = Logic.receiverDestKey(s)
        if (key === "") return
        var cur = receiverDestCache[key]
        if (!force && cur && (cur.loading || cur.loaded)) return
        var tokB58 = Logic.base58Of(s.token_base58 || s.token)
        var ownerB58 = Logic.base58Of(s.beneficiary)
        if (!tokB58 || !ownerB58) return
        var gen = receiverDestGen
        var cGen = connGen
        var next = Object.assign({}, receiverDestCache)
        var prevAcct = (cur && cur.account) ? cur.account : ""
        next[key] = { loading: true, loaded: false, error: "", account: prevAcct }
        receiverDestCache = next
        call("token_setup_plan", [JSON.stringify({ definition: tokB58, owner: ownerB58 })], function(r) {
            if (gen !== root.receiverDestGen) return
            if (!Logic.answerCurrent(cGen, root.connGen, root.hasSigner)) {
                // The signer changed while this read ran. Do not leave the "loading" mark behind
                // (live round 13: "Checking your wallet for a Names account…" stayed for 6 minutes):
                // drop it and ask again for the row on screen.
                var stale = Object.assign({}, root.receiverDestCache)
                if (stale[key] && stale[key].loading) {
                    delete stale[key]
                    root.receiverDestCache = stale
                }
                if (root.hasSigner && root.selected && Logic.receiverDestKey(root.selected) === key)
                    root.ensureReceiverDest(root.selected, false)
                return
            }
            var updated = Object.assign({}, root.receiverDestCache)
            if (!r.ok) {
                updated[key] = { loading: false, loaded: false, error: r.error || Logic.USER_READ_TIMEOUT_LINE }
                root.receiverDestCache = updated
                return
            }
            updated[key] = {
                loading: false,
                loaded: true,
                error: "",
                ready: r.ready === true,
                account: r.account || "",
                account_hex: r.account_hex || "",
                is_ata: r.is_ata === true,
                owner: r.owner || ownerB58,
                owner_hex: r.owner_hex || s.beneficiary || "",
                balance: r.balance !== undefined && r.balance !== null ? String(r.balance) : "0",
                balance_display: r.balance_display || "",
                name: r.name || "",
                symbol: r.symbol || "",
                decimals: r.decimals,
                definition: r.definition || tokB58
            }
            root.receiverDestCache = updated
            if (r.ready === true && r.account) {
                root.tokenHoldings = Logic.mergeResolvedHolding(root.tokenHoldings, r)
            }
        }, 60000)
    }

    function retryReceiverToken() {
        if (selected && !Logic.isNative(selected.token) && !Logic.isEarlier(selected))
            ensureReceiverDest(selected, true)
        readTokenHoldings()
    }

    function scheduleBalanceRetry(gen) {
        if (gen !== balanceGen) return
        var wait = Logic.balanceRetryDelay(balanceTries)
        if (wait > 0) {
            balanceRetryTimer.interval = wait
            balanceRetryTimer.restart()
        } else {
            balanceFailed = true
        }
    }

    function namesAccountsRead(granted) {
        stopBalanceRetry()
        connGen += 1
        newFound = []
        settingsWalletExpanded = false
        walletSwitchPending = true
        listLoadedOnce = false
        // "Acting for" says what Names Wallet gave just now, not the last connection's accounts.
        root.grantedAccounts = Logic.grantedRows(granted)
        if (root.grantedAccounts.length > 0 && (allScannedSchedules.length > 0 || schedules.length > 0)) {
            var immediateNamesRows = Logic.schedulesForWalletSwitch(
                allScannedSchedules.length > 0 ? allScannedSchedules : schedules,
                root.grantedAccounts,
                []
            )
            listGen += 1
            schedules = immediateNamesRows
            pickQuietly(function() { recipientId = recipientSchedules.length ? recipientSchedules[0].id : null })
        }
        balanceAccounts = granted || []
        balanceTries = 1
        var gen = balanceGen
        wallet.balances(function(b) {
            if (gen !== balanceGen) return
            var rows = Logic.namesAccounts({ accounts: balanceAccounts }, b)
            call("set_accounts", [JSON.stringify(rows)], function() {
                if (gen !== balanceGen) return
                accountsSent = true
                startScan()
                readChain()
            })
            if (!Logic.balancesKnown(rows)) scheduleBalanceRetry(gen)
        }, function() {
            if (gen !== balanceGen) return
            var rows = Logic.namesAccounts({ accounts: balanceAccounts }, [])
            call("set_accounts", [JSON.stringify(rows)], function() {
                if (gen !== balanceGen) return
                accountsSent = true
                startScan()
                readChain()
            })
            if (!Logic.balancesKnown(rows)) scheduleBalanceRetry(gen)
        })
    }

    function retryBalances() {
        if (namesState !== "connected" || !balanceAccounts.length) { stopBalanceRetry(); return }
        balanceTries += 1
        var gen = balanceGen
        wallet.balances(function(b) {
            if (gen !== balanceGen) return
            var rows = Logic.namesAccounts({ accounts: balanceAccounts }, b)
            call("set_accounts", [JSON.stringify(rows)], function() {
                if (gen === balanceGen) readAccounts()
            })
            if (Logic.balancesKnown(rows)) balanceFailed = false
            else scheduleBalanceRetry(gen)
        }, function() {
            if (gen !== balanceGen) return
            scheduleBalanceRetry(gen)
        })
    }
    Timer { id: balanceRetryTimer; repeat: false; onTriggered: root.retryBalances() }

    /// R5-9: read the shared accounts' balances again (money can arrive from elsewhere), then what
    /// "Paid from" and the token choices show. On each scan tick and when Vest is shown again.
    function refreshBalances() {
        if (isWalletSigner()) {
            readAccounts()
            readTokenHoldings()
            return
        }
        if (namesState !== "connected") return
        readTokenHoldings()
        if (!balanceAccounts.length || balanceRetryTimer.running) return
        var gen = balanceGen
        wallet.balances(function(b) {
            if (gen !== balanceGen) return
            var rows = Logic.namesAccounts({ accounts: balanceAccounts }, b)
            if (!Logic.balancesKnown(rows)) return
            call("set_accounts", [JSON.stringify(rows)], function() {
                if (gen !== balanceGen) return
                readAccounts()
                readTokenHoldings()
            })
        }, function() {})
    }
    onVisibleChanged: if (visible) refreshBalances()

    /// R5-5: check a typed token address while the person types (after a pause): one light read
    /// of its definition under the network's token program.
    function checkCustomToken() {
        var t = customTokenField.text.trim()
        if (cAssetMode !== "custom" || t === "" || Logic.tokenAddressProblem(t) !== "") { customTokenCheck = null; return }
        customTokenCheck = { text: t, checking: true, ok: false, error: "", name: "" }
        call("check_token", [t], function(r) {
            if (cAssetMode !== "custom" || customTokenField.text.trim() !== t) return
            customTokenCheck = Logic.tokenCheckResult(t, r)
        }, 30000)
    }
    Timer { id: tokenCheckTimer; interval: 700; onTriggered: root.checkCustomToken() }

    /// R5-4: an earlier create's receipt and result go when Create is pressed or the form's kind or
    /// token changes.
    function clearCreateResult() {
        receipt = null
        if (resultAt === "create") say("")
    }

    function openNamesWallet() {
        openingNames = true
        openNamesTimer.restart()
        wallet.open()
    }
    Timer { id: openNamesTimer; interval: 8000; repeat: false; onTriggered: root.openingNames = false }

    /// 1. Connect: the person picks, in the Names app, which accounts Vest may see. The SDK takes
    /// them to Names (Basecamp's navigation intent, declared in metadata.json `uses`) and Names
    /// brings them back once they answer.
    function reportConnectFailure(failure) {
        namesConnectTimer.stop()
        root.accessRequest = null
        root.connecting = false
        var cls = Logic.classifyNamesConnectFailure(failure, root.namesInstallState, root.namesState)
        if (cls.kind === "not_installed" && root.namesInstallState === "unknown")
            root.namesInstallState = "not_installed"
        root.connectErrorKind = cls.kind
        root.connectError = cls.text
        if (!root.hasSigner && root.schedules.length === 0) readChain(true)
    }

    function connectNames(sharedBefore) {
        namesConnectTimer.stop()
        namesRecheckTimer.stop()
        namesConnectGen += 1
        var cGen = namesConnectGen
        connectError = ""
        connectErrorKind = ""
        resultAt = ""
        resultFor = ""
        lastDetail = ""
        say("")
        var startedAt = Date.now()
        var failNotInstalled = function() {
            if (cGen !== root.namesConnectGen) return
            var elapsed = Date.now() - startedAt
            if (elapsed < 220) {
                namesRecheckTimer.pendingGen = cGen
                namesRecheckTimer.interval = 220 - elapsed
                namesRecheckTimer.restart()
                return
            }
            reportConnectFailure({ none: true })
        }
        var startConnect = function() {
            if (cGen !== root.namesConnectGen) return
            if (root.namesInstallState === "not_installed" || root.namesState === "none") {
                failNotInstalled()
                return
            }
            wallet.resetProbe()
            namesConnectTimer.interval = root.namesInstallState === "installed" ? Logic.NAMES_SLOW_TIMEOUT_MS : Logic.NAMES_PROBE_TIMEOUT_MS
            namesConnectTimer.restart()
            wallet.connect("To show your schedules and claim what has unlocked for you", {}, {
                waiting: function(v) {
                    if (cGen !== root.namesConnectGen) return
                    namesConnectTimer.stop()
                    root.namesInstallState = "installed"
                    root.connecting = false
                    root.accessRequest = v
                },
                done: function(v) {
                    if (cGen !== root.namesConnectGen) return
                    namesConnectTimer.stop()
                    root.connecting = false
                    root.accessRequest = null
                    if (v.state === "approved") {
                        root.namesInstallState = "installed"
                        if (wallet.status === "connected") namesAccountsRead(wallet.accounts)
                        else loading = false
                        // After "Share a private account": say so when a public account wasn't ticked again.
                        say(Logic.reshareLine(sharedBefore || [], wallet.accounts), false, Logic.nextLine("connect"))
                    } else if (v.state === "failed") {
                        reportConnectFailure({ error: v.error || Logic.requestLine(v, "the connection") })
                    } else {
                        say(Logic.requestLine(v, "the connection"), true)
                        if (!root.hasSigner && root.schedules.length === 0) readChain(true)
                    }
                },
                failed: function(r) {
                    if (cGen !== root.namesConnectGen) return
                    reportConnectFailure(r)
                }
            })
        }
        connecting = true
        if (namesInstallState === "not_installed" && pkgManagerUnavailable) {
            failNotInstalled()
            return
        }
        if (namesInstallState === "installed") {
            startConnect()
        } else {
            probeInstalledPackages(function() { startConnect() })
        }
    }
    Timer {
        id: namesRecheckTimer
        property int pendingGen: 0
        repeat: false
        onTriggered: {
            if (pendingGen !== root.namesConnectGen || !root.connecting) return
            root.reportConnectFailure({ none: true })
        }
    }
    Timer {
        id: namesConnectTimer; repeat: false
        onTriggered: {
            if (!root.connecting) return
            root.namesConnectGen += 1
            wallet.cancelProbe()
            root.reportConnectFailure({ timedOut: true })
        }
    }

    // ── Wallet folder signer helpers (password kept in memory in the module only) ──

    function openWalletSetup() {
        walletError = ""
        walletSetupOpen = true
        if (walletDirInput === "" && info && info.settings && info.settings.wallet_dir)
            walletDirInput = info.settings.wallet_dir
    }

    /// Open Settings on the LEZ wallet-folder panel with the path field focused.
    function openWalletFolderSettings() {
        walletError = ""
        if (walletDirInput === "" && info && info.settings && info.settings.wallet_dir)
            walletDirInput = info.settings.wallet_dir
        settingsWalletExpanded = true
        tab = "settings"
        page.contentY = 0
        Qt.callLater(root.focusSettingsWalletDir)
    }

    function focusSettingsWalletDir() {
        if (!settingsWalletDir || !settingsWalletDir.visible) return
        var kids = settingsWalletDir.children || []
        for (var i = 0; i < kids.length; i++) {
            if (kids[i] && typeof kids[i].cursorPosition === "number" && typeof kids[i].forceActiveFocus === "function") {
                kids[i].forceActiveFocus()
                return
            }
        }
        settingsWalletDir.forceActiveFocus()
    }

    function openWalletFolder(dirText, pwText) {
        if (!provingLock.canOpenFolder) {
            walletError = provingLock.reason
            return
        }
        var dir = String(dirText || "").trim()
        var pw = String(pwText || "")
        if (typeof bannerWalletPassword !== "undefined") bannerWalletPassword.text = ""
        if (typeof bannerLockedPassword !== "undefined") bannerLockedPassword.text = ""
        if (typeof settingsWalletPassword !== "undefined") settingsWalletPassword.text = ""
        if (dir === "") {
            walletError = "Enter a LEZ wallet folder path (for example, ~/.lee/wallet)."
            return
        }
        walletDirInput = dir
        walletOpening = true
        walletError = ""
        busy = true
        workingOn = "walletOpen"
        resultAt = ""
        resultFor = ""
        lastDetail = ""
        var prevNet = info ? info.network : null
        var scanAlreadyRan = scanDone || scan !== null
        var patch = { signer: "wallet", wallet_dir: dir, password: pw }
        call("configure", [JSON.stringify(patch)], function(r) {
            walletOpening = false
            var outcome = Logic.walletOpenOutcome(r)
            if (outcome.proving || outcome.sending) {
                walletError = outcome.error
                if (walletPrivateJob === null && walletSendJob === null) { busy = false; workingOn = "" }
                return
            }
            if (walletPrivateJob === null && walletSendJob === null) { busy = false; workingOn = "" }
            if (r.network) info = r
            if (!outcome.ok) {
                walletError = outcome.error
                if (outcome.keepReadOnly) readChain(true)
                return
            }
            walletError = ""
            walletSetupOpen = false
            settingsWalletExpanded = false
            accounts = []
            accountsLoaded = false
            accountsRetryCount = 0
            accountsRetryTimer.stop()
            connGen += 1
            newFound = []
            walletSwitchPending = true
            listLoadedOnce = false
            invalidateReceiverDest(false)
            var gotWalletAccounts = Array.isArray(r.wallet_accounts) && r.wallet_accounts.length > 0
            if (gotWalletAccounts) {
                applyWalletAccounts(r.wallet_accounts)
            }
            var resetNeeded = Logic.shouldResetScanOnOpen(prevNet, r.network || null, scanAlreadyRan)
            if (resetNeeded) {
                allScannedSchedules = []
                resetScan()
            } else if (gotWalletAccounts) {
                // Job N #2: show matching schedules already found on the chain at once (zero empty flash).
                var immediateRows = Logic.schedulesForWalletSwitch(allScannedSchedules, accounts, r.cached_schedules)
                listGen += 1
                schedules = immediateRows
                walletSwitchPending = false
                if (immediateRows.length > 0) listLoadedOnce = true
                if (r.cached_names && typeof r.cached_names === "object")
                    names = Object.assign({}, names, r.cached_names)
                if (r.cached_time) setChainTime(r.cached_time)
                pickQuietly(function() { recipientId = recipientSchedules.length ? recipientSchedules[0].id : null })
            }
            accountsSent = false
            walletSendResumeChecked = false
            walletSendResumeTries = 0
            walletProvingResumeChecked = false
            walletProvingResumeTries = 0
            readChain(false, gotWalletAccounts)
            if (receiving && selected && !Logic.isNative(selected.token) && !Logic.isEarlier(selected))
                ensureReceiverDest(selected, true)
            maybeResumeWalletPrivateClaim()
            maybeResumeWalletSend()
            if (resetNeeded || !scanAlreadyRan) startScan()
            say("Opened LEZ wallet folder.")
        }, 60000)
    }

    function closeWalletFolder() {
        if (!provingLock.canCloseFolder) {
            walletError = provingLock.reason
            say(provingLock.reason, true)
            return
        }
        walletError = ""
        if (typeof bannerWalletPassword !== "undefined") bannerWalletPassword.text = ""
        if (typeof bannerLockedPassword !== "undefined") bannerLockedPassword.text = ""
        if (typeof settingsWalletPassword !== "undefined") settingsWalletPassword.text = ""
        busy = true
        workingOn = "walletClose"
        resultAt = ""
        resultFor = ""
        lastDetail = ""
        call("close_wallet", [], function(r) {
            if (!r.ok) {
                if (!(r.proving || r.sending || walletPrivateJob !== null || walletSendJob !== null)) { busy = false; workingOn = "" }
                walletError = r.error || "Couldn't stop using this wallet folder."
                say(walletError, true)
                return
            }
            busy = false
            workingOn = ""
            walletPrivatePollTimer.stop()
            walletProvingResumeTimer.stop()
            walletPrivateJob = null
            walletProvingResumeChecked = false
            walletProvingResumeInFlight = false
            walletProvingResumeTries = 0
            walletSendPollTimer.stop()
            walletSendResumeTimer.stop()
            walletSendJob = null
            walletSendResumeChecked = false
            walletSendResumeInFlight = false
            walletSendResumeTries = 0
            pendingPollInFlight = false
            pendingPollDueKind = ""
            walletCreateSheet = null
            walletTransferSheet = null
            confirm = null
            sheet = null
            connGen += 1
            newFound = []
            walletSwitchPending = true
            cCreator = ""
            tokenHoldings = []
            tokenHoldingsEarlier = []
            tokenHoldingsProgram = ""
            tokenHoldingsLoading = false
            tokenHoldingsError = ""
            tokenHoldingsLoaded = false
            invalidateReceiverDest(false)
            walletDirInput = ""
            walletSetupOpen = false
            settingsWalletExpanded = false
            var namesStillConnected = root.namesState === "connected"
            var remainingNamesAccounts = namesStillConnected
                ? ((wallet.accounts && wallet.accounts.length) ? Logic.grantedRows(wallet.accounts) : root.grantedAccounts)
                : []
            // Job N #7 / Job T #2: keep the full chain pool cached, but when Names Wallet is still
            // connected go straight to Names Wallet's rows (never flashing the read-only list).
            var roRows = Logic.readOnlySchedulesFromCache(allScannedSchedules, r.cached_schedules)
            if (roRows.length > 0)
                allScannedSchedules = Logic.mergeScheduleList(allScannedSchedules, roRows, { walletChanged: false })
            var nextAfterClose = Logic.schedulesAfterCloseWallet(allScannedSchedules, r.cached_schedules, namesStillConnected, remainingNamesAccounts)
            listGen += 1
            if (nextAfterClose.mode === "names") {
                grantedAccounts = remainingNamesAccounts
                accounts = remainingNamesAccounts
                accountsLoaded = nextAfterClose.accountsLoaded
                schedules = nextAfterClose.rows
                walletSwitchPending = true
                listLoadedOnce = nextAfterClose.rows.length > 0
                if (r.network) info = r
            } else {
                accounts = []
                accountsLoaded = false
                if (r.network) info = r
                schedules = roRows
                walletSwitchPending = false
                listLoadedOnce = roRows.length > 0
            }
            if (r.cached_names && typeof r.cached_names === "object")
                names = Object.assign({}, names, r.cached_names)
            if (r.cached_time) setChainTime(r.cached_time)
            pickQuietly(function() { recipientId = (hasSigner && recipientSchedules.length) ? recipientSchedules[0].id : null })
            if (chainOpen && !scanStarted) startScan()
            say("Stopped using the wallet folder.")
            if (nextAfterClose.readChainNow) readChain(true)
            readNames()
        }, 60000)
    }

    function chooseConnectNames() {
        if (!provingLock.canChangeSigner) {
            walletError = provingLock.reason
            say(provingLock.reason, true)
            return
        }
        walletSetupOpen = false
        walletError = ""
        if (walletFolderMode) {
            if (typeof bannerWalletPassword !== "undefined") bannerWalletPassword.text = ""
            if (typeof bannerLockedPassword !== "undefined") bannerLockedPassword.text = ""
            if (typeof settingsWalletPassword !== "undefined") settingsWalletPassword.text = ""
            busy = true
            workingOn = "walletClose"
            call("close_wallet", [], function(r) {
                if (!r.ok) {
                    if (!(r.proving || r.sending || walletPrivateJob !== null || walletSendJob !== null)) { busy = false; workingOn = "" }
                    walletError = r.error || "Couldn't switch to Names Wallet."
                    say(walletError, true)
                    return
                }
                busy = false
                workingOn = ""
                walletPrivatePollTimer.stop()
                walletProvingResumeTimer.stop()
                walletPrivateJob = null
                walletProvingResumeChecked = false
                walletProvingResumeInFlight = false
                walletProvingResumeTries = 0
                walletSendPollTimer.stop()
                walletSendResumeTimer.stop()
                walletSendJob = null
                walletSendResumeChecked = false
                walletSendResumeInFlight = false
                walletSendResumeTries = 0
                pendingPollInFlight = false
                pendingPollDueKind = ""
                walletCreateSheet = null
                walletTransferSheet = null
                confirm = null
                sheet = null
                if (r.network) info = r
                connGen += 1
                newFound = []
                walletSwitchPending = true
                accounts = []
                accountsLoaded = false
                cCreator = ""
                walletDirInput = ""
                var roRowsNames = Logic.readOnlySchedulesFromCache(allScannedSchedules, r.cached_schedules)
                listLoadedOnce = roRowsNames.length > 0
                if (roRowsNames.length > 0) {
                    listGen += 1
                    schedules = roRowsNames
                    walletSwitchPending = false
                    allScannedSchedules = Logic.mergeScheduleList(allScannedSchedules, roRowsNames, { walletChanged: false })
                }
                if (namesState === "otherZone") {
                    openNamesWallet()
                } else {
                    connectNames()
                }
            }, 60000)
            return
        }
        if (namesState === "otherZone") {
            openNamesWallet()
            return
        }
        connectNames()
    }

    // ── Reading ─────────────────────────────────────────────────────────────────────

    /// The vesting module's settings, then the active signer (Names Wallet or saved wallet folder).
    function refresh() {
        var keepResult = arguments.length > 0 && !!arguments[0]
        loading = true
        pkgManagerUnavailable = false
        if (resultBad && !keepResult) say("")
        invalidateReceiverDest(true)
        call("settings", [], function(r) {
            if (!r.ok) { loading = false; if (r.missing) say(r.error, true); return }
            info = r
            fillSettings(r)
            maybeResumePendingFinality()
            kickPendingPoll()
            if (r.signer === "wallet") {
                if (r.wallet_open && Array.isArray(r.wallet_accounts) && r.wallet_accounts.length > 0) {
                    applyWalletAccounts(r.wallet_accounts)
                }
                readChain()
                maybeResumeWalletPrivateClaim()
                maybeResumeWalletSend()
                if (confirm !== null && confirm.needsAtaSetup && confirm.walletSigner) {
                    recheckOpenAtaSheet()
                }
                if (r.connected && !scanBusy) {
                    scanProblem = ""
                    startScan()
                }
                return
            }
            readNames()
        })
        if (chainOpen && !scanBusy) {
            scanProblem = ""
            discoverOnce()
        }
        if (chainOpen) {
            kickPendingPoll()
            if (detachedNamesActions.length > 0) pollDetachedSends()
        }
    }

    function readChain() {
        var bg = arguments.length > 0 && !!arguments[0]
        var skipAccounts = arguments.length > 1 && !!arguments[1]
        if (!skipAccounts) readAccounts()
        var gen = connGen
        listGen += 1
        var lGen = listGen
        readClock(false)
        call("list", [], function(l) {
            // Capture loading before clearing it so the cold-start `list` reply (which itself opens
            // `chainOpen` before the follow-up async `settings` call returns) is never dropped.
            var stillCurrent = Logic.listAnswerCurrent(gen, root.connGen, root.canReadChain, root.loading, l)
            loading = false
            listPending = false
            // The settings read is what opens chainOpen after the first list, so it always runs.
            call("settings", [], function(again) {
                if (again.ok) {
                    var wasOpen = root.walletFolderOpen
                    var wasConnected = root.chainOpen
                    info = again
                    if (again.wallet_open && !wasOpen) {
                        var gotAccounts = Array.isArray(again.wallet_accounts) && again.wallet_accounts.length > 0
                        if (gotAccounts) applyWalletAccounts(again.wallet_accounts)
                        else readAccounts()
                        readTokenHoldings()
                        if (Logic.signerRestoredNeedsListReload(root.schedules, root.listLoadedOnce)) {
                            walletSwitchPending = true
                            listLoadedOnce = false
                            readChain(true, gotAccounts)
                        }
                    } else if (again.connected && !wasConnected && !root.listLoadedOnce && !root.loading && root.schedules.length === 0) {
                        readChain(true)
                    }
                    if (again.connected) startScan()
                }
            })
            // C1 + Job J #4: drop replies from before a disconnect or a newer immediate local update.
            if (!stillCurrent) return
            if (lGen !== root.listGen) return
            var listOutcome = Logic.listRefreshOutcome(l, {
                background: bg,
                scanRunning: scanBusy || (scanStarted && !scanDone),
                hasSchedules: schedules.length > 0,
                listStale: listStale,
                retries: listRetryCount
            })
            if (!listOutcome.ok) {
                if (listOutcome.retry) {
                    listRetryCount += 1
                    listQuietLine = listOutcome.quietLine
                    listRetryTimer.interval = listOutcome.retryDelayMs
                    listRetryTimer.restart()
                    return
                }
                listQuietLine = ""
                if (listOutcome.showRedError) say(listOutcome.error, true)
                return
            }
            listRetryCount = 0
            listQuietLine = ""
            listStale = false
            listLoadedOnce = true
            listRetryTimer.stop()
            var prevSelectedAddr = selected ? (selected.address_base58 || Logic.base58Of(selected.address || "")) : ""
            var incomingRows = (l.schedules || []).map(function(row) {
                return Logic.normalizeRowForSigner(row, root.hasSigner)
            })
            var switched = walletSwitchPending
            if (!l.partial) walletSwitchPending = false
            // Job N #1: preserve rows already on screen across rescans; only remove when chain
            // says the schedule is gone (`l.removed` / `l.hidden`) or the wallet changed.
            schedules = Logic.mergeScheduleList(schedules, incomingRows, {
                walletChanged: switched && !l.partial,
                removed: l.removed || [],
                hidden: l.hidden || []
            })
            if (incomingRows.length > 0 || !hasSigner) {
                allScannedSchedules = Logic.mergeScheduleList(allScannedSchedules, incomingRows, {
                    walletChanged: false,
                    removed: l.removed || [],
                    hidden: l.hidden || []
                })
            }
            newFound = Logic.pruneNewFound(newFound, schedules, hasSigner, activeSignerAccounts)
            hiddenSchedules = l.hidden || []
            names = l.names || ({})
            learnNames()
            if (l.time) setChainTime(l.time)
            if (sheet !== null) {
                var freshSheet = findById(schedules, sheet.schedule.id)
                if (freshSheet && !Logic.isClosed(freshSheet) && !((sheet.kind === "cancel" || sheet.kind === "irrevocable") && Logic.nothingToCancel(freshSheet, viewTime()))) sheet = Object.assign({}, sheet, { schedule: freshSheet })
                else sheet = null
            }
            if (pendingAction !== null && pendingAction.snapshot && !pendingAction.tx) {
                var afterPending = findById(schedules, pendingAction.scheduleId)
                if (Logic.scheduleActionLanded(pendingAction.snapshot, afterPending, pendingAction.kind)) {
                    var pa = pendingAction
                    pendingAction = null
                    pendingPollTimer.stop()
                    resultAt = pa.at
                    resultFor = pa.scheduleId
                    say(Logic.confirmedLine(pa.kind, Logic.cancelRefund(afterPending), pa.tx), false, Logic.nextLine(pa.kind, { isPrivate: !!pa.isPrivate, allClaimed: pa.kind === "claim" && Logic.isFullyClaimed(afterPending) }), false, pa.tx, true)
                } else if (connected && pendingAction.tries < 36 && !pendingPollTimer.running) {
                    pendingPollTimer.restart()
                }
            }
            // A cancel that landed: say what actually went back, once the schedule shows the cancel.
            if (cancelLanded !== null) {
                var cl = cancelLanded
                var refunded = Logic.cancelRefund(findById(schedules, cl.id))
                if (resultAt !== "manage" || resultFor !== cl.id || resultLine !== cl.line) {
                    cancelLanded = null
                } else if (refunded !== "") {
                    cancelLanded = null
                    say(Logic.cancelResultLine(cl.number !== undefined ? cl.number : cl.id, cl.code, refunded, "", false, cl.tx), false, Logic.nextLine("cancel"), false, cl.tx, true)
                }
            }
            if (resultBad && failedAction !== null) {
                var landed = false
                if (failedAction.kind === "create" && failedAction.scheduleAddress) {
                    landed = schedules.some(function(sc) { return Logic.base58Of(sc.address) === failedAction.scheduleAddress })
                } else if (failedAction.snapshot) {
                    landed = Logic.scheduleActionLanded(failedAction.snapshot, findById(schedules, failedAction.scheduleId), failedAction.kind)
                }
                if (landed) {
                    failedAction = null
                    say("")
                    resultAt = ""
                    resultFor = ""
                }
            }
            if (resultAt === "claim" && resultFor !== "") {
                var actedClaim = findById(recipientSchedules, resultFor)
                if (actedClaim) pickQuietly(function() { recipientId = actedClaim.id })
                Qt.callLater(root.scrollResultIntoView)
            }
            var keptSelected = Logic.findScheduleMatch(recipientSchedules, recipientId, prevSelectedAddr)
            if (keptSelected) {
                if (String(keptSelected.id) !== String(recipientId))
                    pickQuietly(function() { recipientId = keptSelected.id })
            } else {
                pickQuietly(function() { recipientId = (hasSigner && recipientSchedules.length) ? recipientSchedules[0].id : null })
            }
            Qt.callLater(root.pickWorkingDest)
            if (!autoTabDone && recipientSchedules.length) {
                autoTabDone = true
                if (tab === "claimable" && claimableSchedules.length === 0 && unvestedSchedules.length > 0) {
                    autoTabSwitching = true
                    tab = "unvested"
                    autoTabSwitching = false
                }
            }
        }, 120000)
        readTokenHoldings()
    }
    Timer { id: listRetryTimer; repeat: false; onTriggered: root.readChain(true) }

    function resetScan() {
        scanRetryTimer.stop()
        scanNextTimer.stop()
        scanFailures = 0
        scanFirstFailureAt = 0
        scanGen += 1
        scanStarted = false
        scanDone = false
        scanDeferred = false
        scan = null
        newFound = []
        skippedNonCanonical = []
        scanProblem = ""
        scanFoundUnread = false
    }

    function startScan() {
        if (!chainOpen || (activeSigner === "names" && !accountsSent) || scanStarted) return
        scanStarted = true
        discoverOnce()
    }

    function showBlockedReason(at, forId) {
        resultAt = String(at || "")
        resultFor = String(forId || "")
        lastDetail = ""
        say(pendingSendRefusalText || Logic.PENDING_SEND_REFUSAL_LINE, true)
    }

    function isDetachedBlocked(kind, sid, addrOrSched) {
        var addr = typeof addrOrSched === "string"
            ? addrOrSched
            : (addrOrSched ? (addrOrSched.address_base58 || addrOrSched.address || "") : "")
        return Logic.isActionBlockedByDetached(detachedWalletSends.concat(detachedNamesActions), kind, sid, addr)
    }

    function startPendingPoll(info) {
        pendingPollTimer.stop()
        pendingActionPollInFlight = false
        var nowMs = Date.now()
        var merged = Object.assign({
            tries: 0,
            includedBlock: 0,
            confirmations: 0,
            finalityDepth: Logic.TX_FINALITY_DEPTH,
            startedAt: nowMs,
            submittedAt: nowMs,
            includedAt: 0,
            lastAdvancedAt: nowMs,
            detached: false
        }, info)
        if (!merged.startedAt) merged.startedAt = nowMs
        if (!merged.submittedAt) merged.submittedAt = merged.startedAt
        if (!merged.lastAdvancedAt) merged.lastAdvancedAt = merged.includedAt || merged.submittedAt
        if (Number(merged.includedBlock) > 0 && !merged.includedAt) merged.includedAt = merged.submittedAt
        pendingAction = merged
        failedAction = null
        if (pendingAction.tx) {
            savePendingNamesAction(pendingAction)
            kickPendingPoll()
        } else {
            pendingPollTimer.restart()
        }
    }

    function kickPendingPoll() {
        if (!pendingAction) { pendingPollTimer.stop(); return }
        if (Logic.shouldPollPendingAction(pendingAction, chainOpen, pendingActionPollInFlight, hasSigner)) {
            pendingPollTimer.stop()
            pollPendingAction()
        }
    }

    function pollPendingAction() {
        if (!pendingAction) { pendingPollTimer.stop(); return }
        if (pendingAction.tx) {
            if (!chainOpen) { pendingPollTimer.stop(); return }
            if (pendingActionPollInFlight) return
            pendingActionPollInFlight = true
            var txHash = String(pendingAction.tx)
            call("wallet_send_status", ["tx:" + txHash], function(r) {
                pendingActionPollInFlight = false
                if (!pendingAction || String(pendingAction.tx || "") !== txHash) return
                var step = Logic.applyPendingTxPoll(pendingAction, r, Date.now(), root.currentScanTip)
                if (step.action === "final") {
                    var donePa = pendingAction
                    pendingAction = null
                    pendingPollTimer.stop()
                    clearPendingNamesRequest()
                    if (donePa.onFinal) {
                        donePa.onFinal(step.outcome.block)
                    } else {
                        var matchedFinal = Logic.findScheduleMatch(schedules, donePa.scheduleId, donePa.scheduleAddress)
                        resultAt = donePa.at
                        resultFor = matchedFinal ? String(matchedFinal.id) : (donePa.scheduleId || "")
                        say(Logic.confirmedLine(donePa.kind, Logic.cancelRefund(matchedFinal), donePa.tx), false, Logic.nextLine(donePa.kind, { isPrivate: !!donePa.isPrivate, allClaimed: donePa.kind === "claim" && Logic.isFullyClaimed(matchedFinal) }), false, donePa.tx, true)
                        readChain(true)
                    }
                    return
                }
                if (step.action === "reverted") {
                    var revPa = pendingAction
                    pendingAction = null
                    pendingPollTimer.stop()
                    clearPendingNamesRequest()
                    resultAt = revPa.at
                    resultFor = revPa.scheduleId || ""
                    say("The transaction was reverted on the network. Nothing changed.", true, "", false, "", true)
                    readChain(true)
                    return
                }
                pendingAction = step.next
                if (step.action === "included" && step.outcome.changed) {
                    savePendingNamesAction(pendingAction)
                    resultAt = pendingAction.at
                    resultFor = pendingAction.scheduleId || ""
                    say(step.statusLine, false, pendingAction.nextWaiting || "Vest keeps checking until the transaction is final (6 blocks).", false, txHash, true)
                } else if (step.action === "pending" && step.outcome.reorged) {
                    savePendingNamesAction(pendingAction)
                    resultAt = pendingAction.at
                    resultFor = pendingAction.scheduleId || ""
                    say(step.statusLine, false, pendingAction.nextWaiting || "Vest keeps checking until the transaction is final (6 blocks).", false, txHash, true)
                }
                if (step.needsListRefresh) readChain(true)
                if (chainOpen && step.keepPolling) pendingPollTimer.restart()
            }, 30000)
            return
        }
        if (!connected) { pendingPollTimer.stop(); return }
        if (pendingAction.tries >= 36) { pendingPollTimer.stop(); return }
        pendingAction.tries += 1
        if (pendingAction.kind === "create" && pendingAction.scheduleAddress) {
            var pa = pendingAction
            call("import_schedule", [pa.scheduleAddress], function(imp) {
                if (!pendingAction || pendingAction !== pa) return
                if (imp.ok) {
                    pendingAction = null
                    pendingPollTimer.stop()
                    applyImportedSchedule(imp)
                    resultAt = "create"
                    resultFor = ""
                    var createdCode = Logic.scheduleCodeShort(pa.scheduleAddress)
                    var createdChainId = imp.chain_id !== undefined && imp.chain_id !== null ? imp.chain_id : ""
                    var createdLabel = createdChainId !== ""
                        ? "schedule " + createdChainId + (createdCode ? " · " + createdCode : "")
                        : (createdCode ? "schedule " + createdCode : "the schedule")
                    say("Created " + createdLabel + (pa.tx ? " · transaction " + Logic.short(pa.tx) : "") + ".", false, Logic.nextLine("create", { id: createdChainId, code: pa.scheduleAddress }), false, pa.tx, true)
                    readChain(true)
                } else if (connected && pa.tries < 36) {
                    pendingPollTimer.restart()
                }
            }, 60000)
            return
        }
        readChain()
    }
    Timer { id: pendingPollTimer; interval: 5000; repeat: false; onTriggered: root.pollPendingAction() }

    function onDisconnected() {
        var willReconnect = arguments.length > 0 && !!arguments[0]
        connGen += 1
        var gen = connGen
        newFound = []
        walletSwitchPending = true
        grantedAccounts = []
        accounts = []
        cCreator = ""
        accountsLoaded = false
        loading = false
        listPending = false
        listLoadedOnce = false
        stopBalanceRetry()
        pendingPollTimer.stop()
        pendingActionPollInFlight = false
        pendingAction = null
        detachedWalletSends = []
        detachedNamesActions = []
        failedAction = null
        sheet = null
        privateClaimGen += 1
        if (claimWatch) { claimWatch.stop(); claimWatch = null }
        if (writeWatch) { writeWatch.stop(); writeWatch = null }
        claimRequest = null
        writeRequest = null
        confirm = null
        claimDest = "public"
        pendingResumeDone = false
        namesRequestResumeDone = false
        clearPendingPrivateClaim()
        clearPendingNamesRequest()
        accountsSent = false
        listRetryTimer.stop()
        listRetryCount = 0
        listQuietLine = ""
        listStale = false
        tokenHoldings = []
        tokenHoldingsEarlier = []
        tokenHoldingsProgram = ""
        tokenHoldingsLoading = false
        tokenHoldingsError = ""
        tokenHoldingsLoaded = false
        invalidateReceiverDest(false)
        cAssetMode = "lez"
        cTokenDef = ""
        cSponsorOn = false
        hiddenSchedules = []
        if (!willReconnect) {
            var roRows = Logic.readOnlySchedulesFromCache(allScannedSchedules, [])
            listGen += 1
            schedules = roRows
            pickQuietly(function() { recipientId = null })
        } else {
            schedules = []
        }
        call("set_accounts", ["[]"], function() {
            if (gen !== root.connGen) return
            if (!willReconnect && !root.hasSigner) {
                readChain(true)
                if (chainOpen && !scanStarted) startScan()
            }
        })
    }

    /// Look for schedules on the chain: one `discover` call at a time, the next as soon as the
    /// last one answers, until the scan reaches the chain's tip; then again every minute. A
    /// schedule it adds or changes is read with the rest (`list`), and new ones paying you are
    /// said in one line.
    // Vest 0.11.0 / Job N #3: only brief synchronous wallet calls pause the scan; a background
    // pending send (walletSendJob once started, or walletPrivateJob) runs on its own worker thread
    // and takes turns with the scan (user reads first, then pending-send poll, then one scan chunk).
    readonly property bool walletWriting: Logic.isBlockingWalletWrite(busy, activeSigner, walletSendJob, walletPrivateJob)
    onWalletWritingChanged: runNextBackgroundTurn()

    function requestPendingPoll(kind) {
        if (kind === "send" && !walletSendJob) return
        if (kind === "private" && !walletPrivateJob) return
        pendingPollDueKind = kind
        runNextBackgroundTurn()
    }

    function runNextBackgroundTurn() {
        var turn = Logic.nextBackgroundTurn({
            userReadsInFlight: root.userReadsInFlight,
            walletWriting: root.walletWriting,
            pendingPollInFlight: root.pendingPollInFlight,
            pendingPollDue: root.pendingPollDueKind !== "",
            scanBusy: root.scanBusy,
            chainOpen: root.chainOpen,
            scanStarted: root.scanStarted,
            scanDone: root.scanDone,
            scanDeferred: root.scanDeferred
        })
        if (turn === "poll") {
            var kind = root.pendingPollDueKind
            root.pendingPollDueKind = ""
            if (kind === "send") root.pollWalletSend()
            else if (kind === "private") root.pollWalletPrivateClaim()
        } else if (turn === "scan") {
            scanNextTimer.restart()
        }
    }

    function discoverOnce() {
        if (scanBusy || !chainOpen) return
        if (Logic.shouldPauseScan(walletWriting, userReadsInFlight, pendingPollInFlight || pendingPollDueKind !== "")) {
            scanDeferred = true
            runNextBackgroundTurn()
            return
        }
        scanDeferred = false
        scanBusy = true
        var gen = scanGen
        var cGen = connGen
        call("discover", ["2000"], function(r) {
            root.lastDetail = ""
            scanBusy = false
            if (!chainOpen || gen !== scanGen) {
                if (chainOpen && (activeSigner !== "names" || accountsSent)) {
                    scanStarted = true
                    runNextBackgroundTurn()
                }
                return
            }
            // New or changed schedules are read with the rest (`list`): when the scan is done, or at most
            // every 30 s while it runs (each read asks the chain for every schedule). Also reload if
            // the disk scan already has known schedules while the view has not loaded a list yet.
            if (Logic.scanNeedsListReload(r, schedules.length, hasSigner, listLoadedOnce)) scanFoundUnread = true
            if (r.ok && Number(r.tip) > 0 && schedules.some(function(sc) { return Logic.claimChainUnconfirmed(sc) && Number(r.tip) > Number(sc.chain_tip || 0) })) {
                scanFoundUnread = true
            }
            if (scanFoundUnread && (r.done || !r.ok || Date.now() - scanReadAt > 30000)) {
                scanFoundUnread = false
                scanReadAt = Date.now()
                listPending = true
                readChain(true)
            }
            if (!r.ok) {
                // Job J #1b: never show a red line for -32008 / oversized range (shrink and retry
                // at once); only show a problem line when unreachable for more than a minute.
                if (Logic.isResponseTooBigError(r.error)) {
                    if (pendingPollDueKind !== "") {
                        scanDeferred = true
                        runNextBackgroundTurn()
                    } else {
                        scanNextTimer.restart()
                    }
                    return
                }
                if (scanFirstFailureAt === 0) scanFirstFailureAt = Date.now()
                scanFailures += 1
                scanProblem = Logic.shouldShowScanProblem(r.error || "no answer", scanFirstFailureAt, Date.now())
                    ? (r.error || "no answer")
                    : ""
                scanRetryTimer.interval = Logic.scanRetryDelay(scanFailures)
                scanRetryTimer.restart()
                if (pendingPollDueKind !== "") runNextBackgroundTurn()
                return
            }
            scanFailures = 0
            scanFirstFailureAt = 0
            scanProblem = ""
            var prevScanTip = scan && scan.tip ? Number(scan.tip) : 0
            scan = r
            if (r.tip) scanSeen = r
            if (r.tip && Number(r.tip) !== prevScanTip) {
                if (pendingAction !== null && pendingAction.tx) {
                    if (resultTx === String(pendingAction.tx)) {
                        resultLine = Logic.namesPendingStatusLine(pendingAction, Number(r.tip))
                    }
                    kickPendingPoll()
                }
                if (detachedNamesActions.length > 0) pollDetachedSends()
            }
            skippedNonCanonical = r.skipped_non_canonical || []
            if (cGen === connGen && hasSigner && r["new"] && r["new"].length)
                newFound = Logic.mergeNewFound(newFound, r["new"], schedules, {
                    hasSigner: hasSigner,
                    cGen: cGen,
                    connGen: connGen,
                    listLoadedOnce: listLoadedOnce,
                    activeSignerAccounts: activeSignerAccounts
                })
            if (r.done && !(Number(r.chain_id_backfill_pending) > 0)) {
                scanDone = true
                if (pendingPollDueKind !== "") runNextBackgroundTurn()
            } else if (pendingPollDueKind !== "") {
                if (r.done) scanDone = true
                scanDeferred = true
                runNextBackgroundTurn()
            } else {
                if (r.done) scanDone = true
                scanNextTimer.restart()
            }
        }, 120000)
    }
    Timer {
        id: scanTimer
        interval: Logic.SCAN_FOLLOW_INTERVAL_MS
        repeat: true
        running: root.chainOpen && root.scanStarted && root.scanDone && !root.scanBusy && root.scanFailures === 0
        onTriggered: {
            var act = Logic.scanTimerAction({
                chainOpen: root.chainOpen,
                scanBusy: root.scanBusy,
                walletWriting: root.walletWriting,
                userReadsInFlight: root.userReadsInFlight,
                pendingPollActive: root.pendingPollInFlight || root.pendingPollDueKind !== ""
            })
            if (act.defer) {
                root.scanDeferred = true
                return
            }
            if (act.run) {
                root.discoverOnce()
                root.refreshBalances()
            }
        }
    }
    Timer { id: scanRetryTimer; repeat: false; onTriggered: root.discoverOnce() }
    Timer { id: scanNextTimer; interval: 400; repeat: false; onTriggered: root.discoverOnce() }

    /// Show LNS names, not addresses: ask the wallet for the confirmed name of every account on
    /// screen (creators, people receiving, our own accounts) and keep it in the name book.
    function learnNames() {
        if (namesState !== "connected") return
        var seen = {}, list = []
        var add = function(hex) { var h = String(hex || "").toLowerCase(); if (/^[0-9a-f]{64}$/.test(h) && !seen[h] && !names[h]) { seen[h] = true; list.push(h) } }
        schedules.forEach(function(sc) { add(sc.creator); add(sc.beneficiary) })
        accounts.forEach(function(a) { add(a.id) })
        list.slice(0, 24).forEach(function(h) {
            wallet.reverse(Logic.base58Of(h), function(rv) {
                if (!rv || !rv.ok || !rv.name) return
                var m = Object.assign({}, root.names); m[h] = rv.name; root.names = m
            })
        })
    }

    function fillSettings(r) {
        var s = r.settings || {}
        walletDirInput = s.wallet_dir || ""
        networkFileField.text = s.network_file || ""
        rpcField.text = s.rpc || ""
        chainField.text = s.chain_id || ""
        zoneField.text = s.zone_id || ""
        programField.text = s.program || ""
        tokenProgramField.text = s.token_program || ""
        lnsField.text = s.lns_registry || ""
        clockField.text = s.clock_elf || ""
    }

    /// The result line under the active section, and what happens next; red only for a problem.
    function say(message, bad, next, openNames, tx, sent, muted) {
        var t = String(message || "").trim()
        resultLine = t === "" ? "" : t.charAt(0).toUpperCase() + t.substr(1) + (/[.?!…]$/.test(t) ? "" : ".")
        resultBad = !!bad
        resultMuted = !bad && !!muted
        resultSent = t !== "" && !!sent
        nextLine = bad ? "" : (next || "")
        resultOpenNames = !!bad && !!openNames
        resultDetail = bad ? lastDetail : ""
        resultTx = !bad && tx ? String(tx) : ""
        if (!bad && resultTx !== "" && resultFor !== "") {
            lastTx = resultTx
            lastTxFor = resultFor
        }
        if (t === "") {
            resultTx = ""
            if (!bad) failedAction = null
        }
        lastDetail = ""
    }

    function copySilent(text) {
        clipboard.text = text
        clipboard.selectAll()
        clipboard.copy()
    }

    /// Vt2 item 5: the pressed link itself says "… copied" (Logic.copyLinkText with `key`); no
    /// line at the page's bottom, and a result kept from a send stays.
    function copy(text, key) {
        if (!text) return
        copySilent(text)
        copiedKey = key
    }

    /// The person has seen the guide: fold it away for this wallet from now on.
    function finishGuide() {
        guideOpen = false
        if (firstAccount === "" || guideDone) return
        var done = ((info && info.settings && info.settings.guide_done) || []).slice()
        done.push(firstAccount)
        call("configure", [JSON.stringify({ guide_done: done })], function(r) { if (r.network) info = r })
    }

    Component.onCompleted: refresh()
    Timer { interval: 1000; repeat: true; running: true; onTriggered: root.tick = Date.now() }
    TextEdit { id: clipboard; visible: false }

    // ── Settings ────────────────────────────────────────────────────────────────────

    function saveNetwork() {
        if (!provingLock.canSaveNetwork) {
            resultAt = "settings"
            resultFor = ""
            say(provingLock.reason, true)
            return
        }
        resultAt = "settings"
        resultFor = ""
        lastDetail = ""
        say("")
        busy = true
        workingOn = "settings"
        var tokenProgOverride = root.tokenProgramLocked && rpcField.text.trim() === "" ? "" : tokenProgramField.text.trim()
        var patch = {
            network_file: networkFileField.text.trim(), rpc: rpcField.text.trim(), chain_id: chainField.text.trim(),
            zone_id: zoneField.text.trim(),
            program: programField.text.trim(), token_program: tokenProgOverride,
            lns_registry: lnsField.text.trim(), clock_elf: clockField.text.trim()
        }
        call("configure", [JSON.stringify(patch)], function(r) {
            if (r.proving || r.sending) {
                if (walletPrivateJob === null && walletSendJob === null) { busy = false; workingOn = "" }
                say(r.error || provingLock.reason, true)
                return
            }
            if (walletPrivateJob === null && walletSendJob === null) { busy = false; workingOn = "" }
            resetScan()
            allScannedSchedules = []
            walletSwitchPending = true
            scanSeen = null
            if (r.network) info = r
            if (r.ok) say("Network settings saved.")
            else say(r.error, true)
            refresh()
        }, 60000)
    }

    function applyImportedSchedule(r) {
        if (!r || !r.schedule) return null
        if (r.already_in_list === true) {
            return Logic.findScheduleByCode(schedules, r.address_base58 || r.id) || findById(schedules, r.id)
        }
        listGen += 1
        schedules = Logic.upsertScheduleRow(schedules, r.schedule, root.hasSigner)
        if (r.time) setChainTime(r.time)
        if (r.names && typeof r.names === "object") {
            names = Object.assign({}, names, r.names)
        }
        return Logic.findScheduleByCode(schedules, r.address_base58 || (r.schedule && (r.schedule.address_base58 || r.schedule.address)) || r.id) || findById(schedules, r.id)
    }

    function selectScheduleTab(row) {
        if (!row) return
        var cat = Logic.receiveCategory(row)
        var isManaged = !!(row.mine && (row.mine.creator || row.mine.cancel_authority || row.mine.milestone_authority))
        if (tab === "claimable" || tab === "unvested" || (tab === "pay" && !isManaged && row.mine && row.mine.beneficiary)) {
            var targetTab = cat === "claimable" ? "claimable" : "unvested"
            if (tab !== targetTab) {
                autoTabSwitching = true
                tab = targetTab
                autoTabSwitching = false
            }
        }
    }

    function doImport() {
        resultAt = "import"
        resultFor = ""
        lastDetail = ""
        if (pendingSendBlocked) { showBlockedReason("import", ""); return }
        var a = Logic.parseScheduleCode(importField.text)
        if (!a.ok) { say("Paste the schedule code the person paying you sent.", true); return }
        var existing = Logic.findScheduleByCode(schedules, importField.text)
        if (existing) {
            importField.text = ""
            selectScheduleTab(existing)
            recipientId = existing.id
            Qt.callLater(root.scrollDetailIntoView)
            say("It's already in your list.")
            return
        }
        busy = true
        workingOn = "import"
        call("import_schedule", [importField.text.trim()], function(r) {
            busy = false
            workingOn = ""
            resultAt = "import"
            if (!r.ok) {
                // Vt2 item 4: another kind of account: plain words; the raw decode error only in the console.
                if (Logic.importWrongKind(r.error)) {
                    console.log("vest: import_schedule: " + r.error + (lastDetail ? " · " + lastDetail : ""))
                    lastDetail = ""
                }
                say(Logic.importProblem(importField.text, r.error), true)
                return
            }
            importField.text = ""
            if (r.already_in_list === true) {
                var alreadyRow = Logic.findScheduleByCode(schedules, r.address_base58 || a.account) || findById(schedules, r.id)
                if (alreadyRow) {
                    selectScheduleTab(alreadyRow)
                    recipientId = alreadyRow.id
                } else {
                    recipientId = r.id
                }
                say("It's already in your list.")
                return
            }
            // Job J #5 + Item 15: insert the row immediately from the imported state, never showing
            // a bogus "Schedule 0" when the schedule's number is not known yet.
            var inserted = applyImportedSchedule(r)
            if (inserted) selectScheduleTab(inserted)
            recipientId = inserted ? inserted.id : r.id
            Qt.callLater(root.scrollDetailIntoView)
            say(Logic.importResultLine(r, inserted, a.account, root.hasSigner), false, Logic.nextLine("import"))
            readChain(true)
        }, 60000)
    }

    // ── Claiming ────────────────────────────────────────────────────────────────────

    /// The choice on the first screen: what the person came to do. Once connected it also opens that tab.
    function pickRole(role) {
        guideRole = role
        if (connected) tab = role === "pay" ? "pay" : (claimableSchedules.length || !unvestedSchedules.length ? "claimable" : "unvested")
    }
    onTabChanged: {
        if (tab === "pay" || tab === "settings") refreshBalances()
        if (tab !== "settings") guideRole = tab === "pay" ? "pay" : "receive"
        if (!claimRequest && !walletPrivateJob && !(walletSendJob && walletSendJob.kind === "claim")) confirm = null
        if (tab !== "pay") { sheet = null; walletCreateSheet = null }
        if (tab !== "claimable" && tab !== "unvested") walletTransferSheet = null
        copiedKey = ""
        if (!autoTabSwitching) {
            if (typeof receiveDetailCard !== "undefined" && receiveDetailCard) receiveDetailCard.resetAnchor()
            page.contentY = 0
            if (!hasSigner) {
                pickQuietly(function() { recipientId = null })
            } else if (typeof receiveDetailCard !== "undefined" && receiveDetailCard && receiveDetailCard.visible) {
                Qt.callLater(receiveDetailCard.syncAnchor)
            }
        }
        Qt.callLater(root.pickWorkingDest)
        // Vt2 item 1: a send's result stays (Logic.resultKept) until another action or Close.
        if (!autoTabSwitching && !Logic.resultKept(resultAt, resultBad, failedAction !== null, resultSent)) {
            say("")
            resultAt = ""
            resultFor = ""
        }
    }

    /// Vt2 item 1: Close under a kept result.
    function closeResult() {
        resultAt = ""
        resultFor = ""
        say("")
    }

    /// Job M #6: explicit user click on "See it under Finished" after a claim lands.
    function goToFinishedSchedule(sid) {
        tab = "unvested"
        var target = findById(closedSchedules, sid) || findById(unvestedSchedules, sid)
        if (target) {
            pickQuietly(function() { recipientId = target.id })
            Qt.callLater(root.scrollDetailIntoView)
        }
    }

    /// Re-open Names Wallet's access sheet so the person can also share a private account.
    function sharePrivateAccount() {
        // 0.9.2: what Vest sees now, to keep "Paid from" and to say if a public account wasn't ticked again.
        var sharedBefore = (wallet.accounts || []).map(function(a) { return String(a && a.account || "") })
        var keepCreator = cCreator
        sharingPrivate = true
        busy = true
        workingOn = "sharePrivate"
        resultAt = ""
        resultFor = ""
        lastDetail = ""
        say("")
        wallet.disconnect(function() {
            onDisconnected(true)
            creatorWanted = keepCreator
            sharingPrivate = false
            busy = false
            workingOn = ""
            connectNames(sharedBefore)
        }, function(r) {
            sharingPrivate = false
            busy = false
            workingOn = ""
            say(r.error || "Couldn't disconnect Names Wallet.", true)
        })
    }

    function savePendingPrivateClaim(req, c) {
        if (!req || !req.request || !c) return
        var kept = JSON.stringify({
            request: req.request,
            id: c.id,
            amount: c.amount || "",
            amountDisplay: c.amountDisplay,
            destAccount: c.destAccount,
            signer: c.signer,
            signerHex: c.signerHex,
            isToken: !!c.isToken,
            disclosure: c.disclosure || ""
        })
        call("configure", [JSON.stringify({ pending_private_claim: kept })], function(r) { if (r.network) info = r })
    }

    function clearPendingPrivateClaim() {
        var cur = info && info.settings && info.settings.pending_private_claim ? String(info.settings.pending_private_claim) : ""
        if (cur === "") return
        call("configure", [JSON.stringify({ pending_private_claim: "" })], function(r) { if (r.network) info = r })
    }

    function savePendingNamesRequest(kind, req, meta) {
        var kept = Logic.serializePendingNamesRequest(kind, req, meta)
        if (kept === "" || kept === lastSavedNamesRequest) return
        lastSavedNamesRequest = kept
        call("configure", [JSON.stringify({ pending_names_request: kept })], function(r) { if (r.network) info = r })
    }

    function savePendingNamesAction(pa) {
        var kept = Logic.serializePendingNamesAction(pa)
        if (kept === "" || kept === lastSavedNamesRequest) return
        lastSavedNamesRequest = kept
        call("configure", [JSON.stringify({ pending_names_request: kept })], function(r) { if (r.network) info = r })
    }

    function clearPendingNamesRequest() {
        var cur = info && info.settings && info.settings.pending_names_request ? String(info.settings.pending_names_request) : ""
        if (cur === "" && lastSavedNamesRequest === "") return
        lastSavedNamesRequest = ""
        call("configure", [JSON.stringify({ pending_names_request: "" })], function(r) { if (r.network) info = r })
    }

    function buildResumedFinalityHandler(pa) {
        var tx = String(pa.tx || "")
        var sid = String(pa.scheduleId || "")
        if (pa.kind === "setup") {
            var tokLabel = pa.tokenName || "token"
            return function() {
                root.resultAt = "claim"
                root.resultFor = sid
                root.setupDone = { id: sid, tokenLabel: tokLabel, tx: tx, account: pa.ataAccount || "", line: Logic.setupDoneLine(pa.needsAtaSetup && pa.ataAccount ? Logic.short(pa.ataAccount) : Logic.labelled(pa.destAccount, root.names), tokLabel) }
                root.say((pa.needsAtaSetup ? "Your fixed " + tokLabel + " account" : "Your " + tokLabel + " holding") + " is set up" + (tx ? " · transaction " + Logic.short(tx) : "") + ". Checking the claim…", false, "", false, tx, true)
                root.invalidateReceiverDest(true)
                root.readTokenHoldings()
                if (root.selected && String(root.selected.id) === sid) root.beginClaim()
            }
        }
        if (pa.kind === "claim") {
            return function() {
                var matched = Logic.findScheduleMatch(root.schedules, sid, pa.scheduleAddress)
                var matchId = matched ? String(matched.id) : sid
                root.failedAction = null
                root.setupDone = null
                root.resultAt = "claim"
                root.resultFor = matchId
                if (matchId !== "") root.applyImmediateClaimUpdate(matchId, { amount: pa.amount || "", claimed_total: "" })
                var claimText = pa.isPrivate
                    ? "Claimed " + (pa.amountDisplay || "") + " privately" + (tx ? " · transaction " + Logic.short(tx) : "") + "."
                    : "Claimed " + (pa.amountDisplay || "") + (tx ? " · transaction " + Logic.short(tx) : "") + "."
                root.say(claimText, false, Logic.nextLine("claim", { isPrivate: !!pa.isPrivate, toLabel: pa.isPrivate ? "" : Logic.claimResultToLabel(pa, root.names), native: !pa.isToken, allClaimed: !!pa.allClaimed }), false, tx, true)
                root.refresh()
            }
        }
        if (pa.kind === "add_token") {
            var addLbl = pa.label || "token"
            return function() {
                root.resultAt = pa.at || "settings"
                root.resultFor = sid
                if (pa.definition) {
                    call("add_token", [pa.definition], function(r) {
                        if (r && r.ok && Array.isArray(r.added_tokens)) addedTokens = r.added_tokens
                        root.say("Set up " + addLbl + (pa.account ? " at " + Logic.short(pa.account) : "") + (tx ? " · transaction " + Logic.short(tx) : "") + ".", false, "", false, tx, true)
                        root.readTokenHoldings()
                    }, 30000)
                } else {
                    root.say("Set up " + addLbl + (tx ? " · transaction " + Logic.short(tx) : "") + ".", false, "", false, tx, true)
                    root.readTokenHoldings()
                }
            }
        }
        return function() {
            root.resultAt = pa.at || ""
            root.resultFor = sid
            root.failedAction = null
            var afterFinal = sid !== "" ? findById(schedules, sid) : null
            root.say(Logic.confirmedLine(pa.actionKind || pa.kind || "write", Logic.cancelRefund(afterFinal), tx), false, "", false, tx, true)
            root.readTokenHoldings()
            root.refresh()
        }
    }

    function detachPendingAction() {
        if (!pendingAction || !pendingAction.tx) return
        var det = Object.assign({}, pendingAction, { detached: true })
        pendingAction = null
        pendingPollTimer.stop()
        detachedNamesActions = detachedNamesActions.filter(function(item) {
            return String(item.tx || "") !== String(det.tx || "")
        }).concat([det])
        savePendingNamesAction(det)
        busy = false
        workingOn = ""
        resultAt = det.at || ""
        resultFor = det.scheduleId || ""
        say("Stopped waiting here. " + Logic.STOP_WAITING_NOTE, false, "", false, det.tx, true)
        detachedPollTimer.restart()
    }

    function detachCurrentSend(job) {
        if (!job || !job.job) return
        var jobId = String(job.job)
        var isPriv = walletPrivateJob !== null && String(walletPrivateJob.job || "") === jobId
        var snapshot = Object.assign({}, job, {
            kind: isPriv ? "claim_private" : String(job.kind || ""),
            detached: true
        })
        call("wallet_send_status", ["detach:" + jobId], function(r) {
            if (isPriv) {
                walletPrivatePollTimer.stop()
                walletPrivateJob = null
            } else if (walletSendJob !== null && String(walletSendJob.job || "") === jobId) {
                walletSendPollTimer.stop()
                walletSendJob = null
            }
            pendingPollInFlight = false
            pendingPollDueKind = ""
            busy = false
            workingOn = ""
            if (snapshot.kind === "claim" || snapshot.kind === "claim_private") confirm = null
            if (snapshot.kind === "add_token") addTokenSheet = null
            detachedWalletSends = detachedWalletSends.filter(function(item) {
                return String(item.job || "") !== jobId
            }).concat([snapshot])
            resultAt = snapshot.resultAt || ""
            resultFor = snapshot.resultFor || ""
            say("Stopped waiting here. " + Logic.STOP_WAITING_NOTE, false, "", false, snapshot.txHash || "", true)
            detachedPollTimer.restart()
            Qt.callLater(root.runNextBackgroundTurn)
        }, 30000)
    }

    function pollDetachedSends() {
        if (!chainOpen) return
        if (walletFolderOpen) {
            call("wallet_send_status", ["detached"], function(r) {
                if (!r || !r.ok || !Array.isArray(r.jobs)) return
                var stillRunning = []
                for (var i = 0; i < r.jobs.length; i++) {
                    var item = r.jobs[i]
                    if (!item || !item.job) continue
                    var st = String(item.state || item.status || "")
                    var existing = null
                    for (var k = 0; k < detachedWalletSends.length; k++) {
                        if (String(detachedWalletSends[k].job || "") === String(item.job)) { existing = detachedWalletSends[k]; break }
                    }
                    if (st === "done" || st === "failed") {
                        var kind = String(item.kind || (existing && existing.kind) || "")
                        var sid = item.schedule_id !== undefined && item.schedule_id !== null ? String(item.schedule_id) : (existing ? String(existing.scheduleId || "") : "")
                        var tx = (item.tx_hash ? String(item.tx_hash) : "") || (item.result && item.result.tx && item.result.tx.hash ? String(item.result.tx.hash) : "") || (existing && existing.txHash ? String(existing.txHash) : "")
                        if (st === "done") {
                            resultAt = (existing && existing.resultAt) || (kind === "claim" || kind === "claim_private" ? "claim" : (kind === "create" ? "create" : ""))
                            resultFor = (existing && existing.resultFor) || sid
                            var resObj = item.result || item
                            if (existing && existing.onDone) {
                                existing.onDone(resObj, existing.sentValues || null)
                            } else if (kind === "claim" || kind === "claim_private") {
                                if (sid !== "") applyImmediateClaimUpdate(sid, resObj)
                                say("Claimed" + (resObj.amount_display ? " " + resObj.amount_display : "") + (kind === "claim_private" ? " privately" : "") + Logic.txFeeSuffix(resObj, root.nativeDecimals) + (tx ? " · transaction " + Logic.short(tx) : "") + ".", false, "", false, tx, true)
                            } else {
                                say("Transaction confirmed" + Logic.txFeeSuffix(resObj, root.nativeDecimals) + (tx ? " · transaction " + Logic.short(tx) : "") + ".", false, "", false, tx, true)
                            }
                            refreshAfterWalletWrite()
                        } else {
                            var errText = (item.result && item.result.error) || item.error || "The transaction failed."
                            resultAt = (existing && existing.resultAt) || ""
                            resultFor = (existing && existing.resultFor) || sid
                            say(Logic.mapAlreadyPendingError(errText, item.signer || ""), true, "", false, "", true)
                            refreshAfterWalletWrite()
                        }
                    } else if (st === "running") {
                        stillRunning.push(Object.assign({}, existing || {}, {
                            job: String(item.job),
                            kind: String(item.kind || (existing && existing.kind) || ""),
                            scheduleId: item.schedule_id !== undefined && item.schedule_id !== null ? String(item.schedule_id) : (existing ? String(existing.scheduleId || "") : ""),
                            txHash: item.tx_hash ? String(item.tx_hash) : (existing ? String(existing.txHash || "") : ""),
                            includedBlock: Number(item.included_block) || 0,
                            confirmations: Number(item.confirmations) || 0,
                            finalityDepth: Number(item.finality_depth) > 0 ? Number(item.finality_depth) : Logic.TX_FINALITY_DEPTH,
                            detached: true
                        }))
                    }
                }
                detachedWalletSends = stillRunning
            }, 30000)
        }
        if (detachedNamesActions.length > 0) {
            var currentDetNames = detachedNamesActions.slice()
            for (var n = 0; n < currentDetNames.length; n++) {
                (function(detPa) {
                    var txHash = String(detPa.tx || "")
                    if (!txHash) return
                    call("wallet_send_status", ["tx:" + txHash], function(r) {
                        var outcome = Logic.namesPendingTxOutcome(detPa, r)
                        if (outcome.action === "final") {
                            detachedNamesActions = detachedNamesActions.filter(function(x) { return String(x.tx || "") !== txHash })
                            clearPendingNamesRequest()
                            var handler = detPa.onFinal || buildResumedFinalityHandler(detPa)
                            handler(outcome.block)
                        } else if (outcome.action === "reverted") {
                            detachedNamesActions = detachedNamesActions.filter(function(x) { return String(x.tx || "") !== txHash })
                            clearPendingNamesRequest()
                            resultAt = detPa.at || ""
                            resultFor = detPa.scheduleId || ""
                            say("The transaction was reverted on the network. Nothing changed.", true, "", false, "", true)
                            readChain(true)
                        } else if (outcome.action === "included") {
                            detachedNamesActions = detachedNamesActions.map(function(x) {
                                if (String(x.tx || "") !== txHash) return x
                                return Object.assign({}, x, { includedBlock: outcome.block, confirmations: outcome.confirmations, finalityDepth: outcome.finalityDepth })
                            })
                            if (outcome.changed) readChain(true)
                        } else if (outcome.action === "pending" && outcome.reorged) {
                            detachedNamesActions = detachedNamesActions.map(function(x) {
                                if (String(x.tx || "") !== txHash) return x
                                var reset = Object.assign({}, x, { includedBlock: 0, confirmations: 0, includedAt: 0, finalityDepth: outcome.finalityDepth })
                                savePendingNamesAction(reset)
                                return reset
                            })
                            readChain(true)
                        }
                    }, 30000)
                })(currentDetNames[n])
            }
        }
    }
    Timer {
        id: detachedPollTimer
        interval: 15000
        repeat: true
        running: root.chainOpen && (root.detachedWalletSends.length > 0 || root.detachedNamesActions.length > 0)
        onTriggered: root.pollDetachedSends()
    }

    function maybeResumePendingFinality() {
        var raw = info && info.settings && info.settings.pending_names_request ? String(info.settings.pending_names_request) : ""
        if (raw === "") return
        var pa = Logic.parseResumablePendingFinality(raw, pendingAction, detachedNamesActions)
        if (!pa) return
        lastSavedNamesRequest = raw
        pa.onFinal = buildResumedFinalityHandler(pa)
        if (pa.detached) {
            detachedNamesActions = detachedNamesActions.filter(function(item) {
                return String(item.tx || "") !== String(pa.tx || "")
            }).concat([pa])
            if (chainOpen) pollDetachedSends()
            detachedPollTimer.restart()
            return
        }
        if (hasSigner && (pa.kind === "claim" || pa.kind === "setup") && pa.scheduleId !== "") {
            pickQuietly(function() { root.recipientId = pa.scheduleId })
            if (!receiving) {
                autoTabSwitching = true
                tab = "claimable"
                autoTabSwitching = false
            }
        }
        resultAt = pa.at
        resultFor = pa.scheduleId || ""
        say(Logic.namesPendingStatusLine(pa, root.currentScanTip), false, pa.nextWaiting || "Vest keeps checking until the transaction is final (6 blocks).", false, pa.tx, true)
        startPendingPoll(pa)
    }

    function withdrawResumedNamesRequest() {
        if (claimRequest !== null && claimRequest.request) {
            withdrawClaim()
            return
        }
        if (writeRequest !== null && writeRequest.request) {
            var reqId = writeRequest.request
            wallet.withdraw(reqId, function() {}, function(r) {
                if (Logic.isUnknownNamesRequestError(r && r.error)) {
                    clearPendingNamesRequest()
                    if (writeWatch) { writeWatch.stop(); writeWatch = null }
                    writeRequest = null
                    busy = false
                    workingOn = ""
                    readChain(true)
                    return
                }
                say((r && r.error) || "Couldn't withdraw the request.", true)
            })
        }
    }

    function maybeResumeNamesRequest() {
        if (namesRequestResumeDone || claimRequest !== null || writeRequest !== null || pendingAction !== null) return
        namesRequestResumeDone = true
        var raw = info && info.settings && info.settings.pending_names_request ? String(info.settings.pending_names_request) : ""
        if (raw === "") return
        var saved = Logic.parsePendingNamesRequest(raw)
        if (!saved) { clearPendingNamesRequest(); return }
        lastSavedNamesRequest = raw
        if (saved.phase === "finality" && saved.tx !== "") {
            maybeResumePendingFinality()
            kickPendingPoll()
            return
        }
        if (saved.kind === "claim" || saved.kind === "setup") {
            var sid = saved.id
            if (sid !== "") pickQuietly(function() { root.recipientId = sid })
            if (!receiving) {
                autoTabSwitching = true
                tab = "claimable"
                autoTabSwitching = false
            }
            var resumedSchedule = findById(schedules, sid)
            confirm = Logic.resumedNamesConfirm(saved, resumedSchedule)
            busy = true
            workingOn = saved.kind === "setup" ? "setup" : "claim"
            claimRequest = {
                request: saved.request,
                state: saved.tx ? "sent" : (saved.state || "pending"),
                tx: saved.tx || "",
                amountDisplay: saved.amountDisplay || "",
                scheduleId: sid,
                isSetup: saved.kind === "setup",
                resumed: true
            }
            var isSetup = saved.kind === "setup"
            var tokLabel = saved.tokenName || (resumedSchedule && (resumedSchedule.tokenLabel || resumedSchedule.token_name)) || "token"
            claimWatch = wallet.watch(saved.request, {
                update: function(v) {
                    v.amountDisplay = saved.amountDisplay || ""
                    v.scheduleId = sid
                    v.isSetup = isSetup
                    v.resumed = !!(root.claimRequest && root.claimRequest.resumed)
                    root.claimRequest = v
                    savePendingNamesRequest(saved.kind, v, saved)
                },
                done: function(v) {
                    root.busy = false
                    root.workingOn = ""
                    root.claimRequest = null
                    root.claimWatch = null
                    root.confirm = null
                    root.resultAt = "claim"
                    root.resultFor = sid
                    var tx = Logic.requestTx(v)
                    var schedRow = findById(schedules, sid)
                    var schedAddr = (saved.scheduleAddress || (schedRow && (schedRow.address_base58 || schedRow.address)) || "")
                    if (isSetup) {
                        var finishResumedSetup = function() {
                            root.resultAt = "claim"
                            root.resultFor = sid
                            root.setupDone = { id: sid, tokenLabel: tokLabel, tx: tx, account: saved.ataAccount || "", line: Logic.setupDoneLine(saved.needsAtaSetup && saved.ataAccount ? Logic.short(saved.ataAccount) : Logic.labelled(saved.destAccount, root.names), tokLabel) }
                            root.say((saved.needsAtaSetup ? "Your fixed " + tokLabel + " account" : "Your " + tokLabel + " holding") + " is set up" + (tx ? " · transaction " + Logic.short(tx) : "") + ". Checking the claim…", false, "", false, tx, true)
                            root.invalidateReceiverDest(true)
                            root.readTokenHoldings()
                            if (root.selected && String(root.selected.id) === sid) root.beginClaim()
                        }
                        if ((v.state === "done" || Logic.isSentWaiting(v)) && tx !== "") {
                            var rSetupNext = "Once it is final (6 blocks), Vest checks the claim automatically."
                            root.say(Logic.sentWaitingLine({ tx: tx }), false, rSetupNext, false, tx, true)
                            root.startPendingPoll({ kind: "setup", scheduleId: sid, scheduleAddress: schedAddr, at: "claim", tx: tx, nextWaiting: rSetupNext, tokenName: tokLabel, needsAtaSetup: !!saved.needsAtaSetup, ataAccount: saved.ataAccount || "", destAccount: saved.destAccount || "", to: saved.to || "", onFinal: finishResumedSetup })
                        } else if (v.state === "done") {
                            clearPendingNamesRequest()
                            finishResumedSetup()
                        } else if (Logic.isSentWaiting(v)) {
                            clearPendingNamesRequest()
                            root.say(Logic.sentWaitingLine(v), false, "Once it has landed, press Check claim again: the claim follows.", false, tx, true)
                        } else {
                            clearPendingNamesRequest()
                            var sBad = Logic.isSendFailure(v)
                            root.say(Logic.sendFailedLine(v, "the " + tokLabel + " account set-up"), sBad, "", Logic.sendFailedInNames(v) || Logic.isFeeReserveFailure(v), "", sBad)
                        }
                        return
                    }
                    var finishResumedClaim = function() {
                        root.failedAction = null
                        root.setupDone = null
                        root.resultAt = "claim"
                        root.resultFor = sid
                        root.applyImmediateClaimUpdate(sid, { amount: saved.amount || "", claimed_total: "" })
                        root.say("Claimed " + (saved.amountDisplay || "") + (tx ? " · transaction " + Logic.short(tx) : "") + ".", false, Logic.nextLine("claim", { toLabel: Logic.claimResultToLabel(saved, root.names), native: !saved.isToken, allClaimed: !!saved.allClaimed }), false, tx, true)
                        root.refresh()
                    }
                    if ((v.state === "done" || Logic.isSentWaiting(v)) && tx !== "") {
                        var rClaimNext = "Vest keeps checking until the transaction is final (6 blocks)."
                        root.say(Logic.sentWaitingLine({ tx: tx }), false, rClaimNext, false, tx, true)
                        root.startPendingPoll({ kind: "claim", isPrivate: false, scheduleId: sid, scheduleAddress: schedAddr, snapshot: saved.snapshot || Logic.scheduleSnapshot(schedRow), at: "claim", tx: tx, nextWaiting: rClaimNext, amount: saved.amount || "", amountDisplay: saved.amountDisplay || "", destAccount: saved.destAccount || "", feePayer: saved.feePayer || "", isToken: !!saved.isToken, isAta: !!saved.isAta, tokenName: saved.tokenName || "", to: saved.to || "", allClaimed: !!saved.allClaimed, onFinal: finishResumedClaim })
                    } else if (v.state === "done") {
                        clearPendingNamesRequest()
                        finishResumedClaim()
                    } else if (Logic.isSentWaiting(v)) {
                        clearPendingNamesRequest()
                        root.say(Logic.sentWaitingLine(v), false, "Vest refreshes until the schedule shows the claim.", false, tx, true)
                        root.startPendingPoll({ kind: "claim", isPrivate: false, scheduleId: sid, scheduleAddress: schedAddr, snapshot: saved.snapshot || Logic.scheduleSnapshot(schedRow), at: "claim", tx: tx })
                        root.refresh()
                    } else {
                        clearPendingNamesRequest()
                        var cRes = Logic.namesRequestResult(v, "the claim")
                        root.failedAction = cRes.bad ? { kind: "claim", scheduleId: sid, snapshot: saved.snapshot || Logic.scheduleSnapshot(schedRow) } : null
                        root.say(cRes.line, cRes.bad, "", cRes.openNames, "", cRes.keep, cRes.muted)
                        Qt.callLater(root.scrollResultIntoView)
                        root.refresh(true)
                    }
                },
                failed: function(r) {
                    clearPendingNamesRequest()
                    root.busy = false
                    root.workingOn = ""
                    root.claimRequest = null
                    root.claimWatch = null
                    root.confirm = null
                    if (Logic.isUnknownNamesRequestError(r && r.error)) {
                        root.readChain(true)
                        return
                    }
                    root.resultAt = "claim"
                    root.resultFor = sid
                    var m = Logic.namesCallError(r && r.error)
                    root.lastDetail = m.detail
                    root.say(m.line, true, "", false, "", true)
                }
            })
            return
        }
        var thing = Logic.resumedNamesWhat(saved)
        busy = true
        workingOn = saved.kind === "add_token" ? "add_token" : (saved.actionKind || "write")
        writeRequest = {
            request: saved.request,
            state: saved.tx ? "sent" : (saved.state || "pending"),
            tx: saved.tx || "",
            what: thing,
            kind: saved.kind,
            resumed: true
        }
        writeWatch = wallet.watch(saved.request, {
            update: function(v) {
                var tx = Logic.requestTx(v)
                root.writeRequest = { request: (v && v.request) || saved.request, state: (v && v.state) || "", tx: tx, what: thing, kind: saved.kind, resumed: true }
                savePendingNamesRequest(saved.kind, v, saved)
            },
            done: function(v) {
                root.writeWatch = null
                root.writeRequest = null
                root.busy = false
                root.workingOn = ""
                var tx = Logic.requestTx(v)
                var targetAt = saved.targetAt || (saved.source === "pay" ? "create" : (saved.source === "receive" ? "claim" : ""))
                var targetFor = saved.targetFor || ""
                root.resultAt = targetAt
                root.resultFor = targetFor
                if (saved.kind === "add_token") {
                    var tokLbl = saved.label || "token"
                    var finishResumedAdd = function() {
                        if (saved.definition) {
                            call("add_token", [saved.definition], function(r) {
                                if (r && r.ok && Array.isArray(r.added_tokens)) addedTokens = r.added_tokens
                                root.say("Set up " + tokLbl + (saved.account ? " at " + Logic.short(saved.account) : "") + (tx ? " · transaction " + Logic.short(tx) : "") + ".", false, "", false, tx, true)
                                root.readTokenHoldings()
                            }, 30000)
                        } else {
                            root.say("Set up " + tokLbl + (tx ? " · transaction " + Logic.short(tx) : "") + ".", false, "", false, tx, true)
                            root.readTokenHoldings()
                        }
                    }
                    if ((v.state === "done" || Logic.isSentWaiting(v)) && tx !== "") {
                        var addNext = "Once it is final (6 blocks), your fixed " + tokLbl + " account is ready."
                        root.say(Logic.sentWaitingLine({ tx: tx }), false, addNext, false, tx, true)
                        root.startPendingPoll({ kind: "add_token", scheduleId: targetFor, at: targetAt, tx: tx, nextWaiting: addNext, source: saved.source || "", definition: saved.definition || "", label: tokLbl, account: saved.account || "", onFinal: finishResumedAdd })
                    } else if (v.state === "done") {
                        clearPendingNamesRequest()
                        finishResumedAdd()
                    } else if (Logic.isSentWaiting(v)) {
                        clearPendingNamesRequest()
                        root.say(Logic.sentWaitingLine(v), false, "Once it has landed, your fixed " + tokLbl + " account is ready.", false, tx, true)
                    } else {
                        clearPendingNamesRequest()
                        var aBad = Logic.isSendFailure(v)
                        root.say(Logic.sendFailedLine(v, thing), aBad, "", Logic.sendFailedInNames(v) || Logic.isFeeReserveFailure(v), "", aBad)
                    }
                    return
                }
                var finishResumedWrite = function() {
                    root.resultAt = targetAt
                    root.resultFor = targetFor
                    root.failedAction = null
                    root.say(Logic.confirmedLine(saved.actionKind || "write", "", tx), false, "", false, tx, true)
                    root.readTokenHoldings()
                    root.refresh()
                }
                if ((v.state === "done" || Logic.isSentWaiting(v)) && tx !== "") {
                    var wNext = "Vest keeps checking until the transaction is final (6 blocks)."
                    root.say(Logic.sentWaitingLine({ tx: tx }), false, wNext, false, tx, true)
                    root.startPendingPoll({ kind: saved.actionKind || "write", actionKind: saved.actionKind || "write", scheduleId: targetFor, snapshot: saved.snapshot, scheduleAddress: saved.scheduleAddress || "", at: targetAt, tx: tx, nextWaiting: wNext, onFinal: finishResumedWrite })
                } else if (v.state === "done") {
                    clearPendingNamesRequest()
                    finishResumedWrite()
                } else if (Logic.isSentWaiting(v)) {
                    clearPendingNamesRequest()
                    root.say(Logic.sentWaitingLine(v), false, "Vest refreshes until the schedule shows the change.", false, tx, true)
                    root.startPendingPoll({ kind: saved.actionKind || "write", scheduleId: targetFor, snapshot: saved.snapshot, scheduleAddress: saved.scheduleAddress || "", at: targetAt, tx: tx })
                    root.refresh()
                } else {
                    clearPendingNamesRequest()
                    var wRes = Logic.namesRequestResult(v, thing)
                    root.say(wRes.line, wRes.bad, "", wRes.openNames, "", wRes.keep, wRes.muted)
                    Qt.callLater(root.scrollResultIntoView)
                    root.refresh(true)
                }
            },
            failed: function(r) {
                clearPendingNamesRequest()
                root.writeWatch = null
                root.writeRequest = null
                root.busy = false
                root.workingOn = ""
                if (Logic.isUnknownNamesRequestError(r && r.error)) {
                    root.readChain(true)
                    return
                }
                var m = Logic.namesCallError(r && r.error)
                root.lastDetail = m.detail
                root.say(m.line, true, "", false, "", true)
            }
        })
    }

    function maybeResumePrivateClaim() {
        if (pendingResumeDone || claimRequest !== null) return
        pendingResumeDone = true
        var raw = info && info.settings && info.settings.pending_private_claim ? String(info.settings.pending_private_claim) : ""
        if (raw === "") return
        var saved = null
        try { saved = JSON.parse(raw) } catch (error) { clearPendingPrivateClaim(); return }
        if (!saved || !saved.request) { clearPendingPrivateClaim(); return }
        privateClaimGen += 1
        var gen = privateClaimGen
        if (saved.id !== undefined && saved.id !== "") root.recipientId = saved.id
        var resumedSchedule = findById(schedules, saved.id)
        confirm = {
            id: String(saved.id || ""),
            isPrivate: true,
            isToken: !!saved.isToken,
            vestsOverTime: Logic.vestsOverTime(resumedSchedule),
            amount: saved.amount || "",
            amountDisplay: saved.amountDisplay || "",
            destAccount: saved.destAccount || "",
            signer: saved.signer || "",
            signerHex: saved.signerHex || "",
            disclosure: saved.disclosure || "",
            checkingFee: true,
            checkStartedAt: Date.now(),
            needsProver: false,
            quoteChecked: false,
            checkResult: null,
            feeText: "Working out the fee…",
            fee: { ok: false, message: "Checking your private claim in Names Wallet…" }
        }
        claimRequest = { request: saved.request, state: "pending" }
        claimWatch = wallet.watch(saved.request, privateClaimHandlers(gen, saved.id, saved.amountDisplay, !!saved.isToken, Logic.scheduleSnapshot(resumedSchedule)))
    }

    function privateClaimHandlers(gen, scheduleId, amountDisplay, isToken, snapshot) {
        return {
            sent: function(v, watch) {
                if (gen !== root.privateClaimGen) {
                    if (watch) watch.stop()
                    if (v && v.request) wallet.withdraw(v.request, function() {}, function() {})
                    return
                }
                v.amountDisplay = amountDisplay
                v.isToken = isToken
                v.scheduleId = String(scheduleId || "")
                root.claimWatch = watch
                root.claimRequest = v
                savePendingPrivateClaim(v, root.confirm)
                handlePrivateUpdate(gen, scheduleId, v)
            },
            update: function(v) {
                if (gen !== root.privateClaimGen) return
                v.amountDisplay = amountDisplay
                v.isToken = isToken
                v.scheduleId = String(scheduleId || "")
                root.claimRequest = v
                handlePrivateUpdate(gen, scheduleId, v)
            },
            done: function(v) {
                if (gen !== root.privateClaimGen) return
                clearPendingPrivateClaim()
                root.busy = false
                root.workingOn = ""
                root.claimRequest = null
                root.claimWatch = null
                var sid = String(scheduleId || "")
                var tx = Logic.requestTx(v)
                var finishPrivateClaim = function() {
                    root.confirm = null
                    root.resultAt = "claim"
                    root.resultFor = sid
                    root.failedAction = null
                    root.say("Claimed " + (amountDisplay || "") + " privately" + (tx ? " · transaction " + Logic.short(tx) : "") + ".", false, Logic.nextLine("claim", { isPrivate: true, native: !isToken, allClaimed: Logic.claimTakesTheRest(root.findById(root.schedules, sid)) }), false, tx, true)
                    root.refresh()
                }
                if ((v.state === "done" || Logic.isSentWaiting(v)) && tx !== "") {
                    root.confirm = null
                    root.resultAt = "claim"
                    root.resultFor = sid
                    var privSched = findById(root.schedules, sid)
                    var privAddr = privSched ? (privSched.address_base58 || privSched.address || "") : ""
                    var privWaitNext = "Vest keeps checking until the transaction is final (6 blocks)."
                    root.say(Logic.sentWaitingLine({ tx: tx }), false, privWaitNext, false, tx, true)
                    root.startPendingPoll({ kind: "claim", isPrivate: true, scheduleId: sid, scheduleAddress: privAddr, amountDisplay: amountDisplay || "", isToken: !!isToken, allClaimed: Logic.claimTakesTheRest(privSched), snapshot: snapshot || Logic.scheduleSnapshot(privSched), at: "claim", tx: tx, nextWaiting: privWaitNext, onFinal: finishPrivateClaim })
                } else if (v.state === "done") {
                    finishPrivateClaim()
                } else if (Logic.isSentWaiting(v)) {
                    root.confirm = null
                    root.resultAt = "claim"
                    root.resultFor = sid
                    root.say(Logic.sentWaitingLine(v), false, "Vest refreshes until the schedule shows the claim.", false, tx, true)
                    root.startPendingPoll({ kind: "claim", isPrivate: true, scheduleId: sid, snapshot: snapshot || Logic.scheduleSnapshot(findById(root.schedules, sid)), at: "claim", tx: tx })
                    root.refresh()
                } else if (root.confirm && root.confirm.isPrivate && root.confirm.checkResult && !root.confirm.fee.ok && v.state === "cancelled") {
                    // Withdrawn automatically after a fee check refusal; keep the sheet visible with the action.
                } else {
                    root.confirm = null
                    root.resultAt = "claim"
                    root.resultFor = sid
                    var pRes = Logic.namesRequestResult(v, "the private claim")
                    root.failedAction = pRes.bad ? { kind: "claim", scheduleId: sid, snapshot: snapshot || Logic.scheduleSnapshot(findById(root.schedules, sid)) } : null
                    root.say(pRes.line, pRes.bad, "", pRes.openNames, "", pRes.keep, pRes.muted)
                    Qt.callLater(root.scrollResultIntoView)
                    root.refresh(true)
                }
            },
            failed: function(r) {
                if (gen !== root.privateClaimGen) return
                clearPendingPrivateClaim()
                root.busy = false
                root.workingOn = ""
                root.claimRequest = null
                root.claimWatch = null
                root.confirm = null
                var sid = String(scheduleId || "")
                root.resultAt = "claim"
                root.resultFor = sid
                root.failedAction = { kind: "claim", scheduleId: sid, snapshot: snapshot || Logic.scheduleSnapshot(findById(root.schedules, sid)) }
                root.say(r.error || "Couldn't ask Names Wallet for a private claim.", true, "", false, "", true)
            }
        }
    }

    function handlePrivateUpdate(gen, scheduleId, v) {
        if (gen !== root.privateClaimGen || !root.confirm || !root.confirm.isPrivate) return
        if (v.state === "running") {
            root.busy = true
            root.workingOn = "claim"
            if (root.confirm.needsProver || root.confirm.checkingFee) {
                var resumedFee = root.confirm.feeText === "Working out the fee…" ? "Approved in Names Wallet" : root.confirm.feeText
                var resumedMsg = root.confirm.checkResult ? root.confirm.fee.message : ""
                root.confirm = Object.assign({}, root.confirm, {
                    needsProver: false,
                    checkingFee: false,
                    feeText: resumedFee,
                    fee: { ok: true, message: resumedMsg }
                })
            }
            return
        }
        if (v.check === "needs_prover") {
            if (!root.confirm.needsProver)
                root.confirm = Object.assign({}, root.confirm, { needsProver: true, checkingFee: true })
            return
        }
        if (v.check === "running" && root.confirm.needsProver) {
            root.confirm = Object.assign({}, root.confirm, { needsProver: false })
            return
        }
        if (v.check === "failed") {
            root.confirm = Object.assign({}, root.confirm, {
                needsProver: false,
                checkingFee: false,
                feeText: "Couldn't check the fee",
                fee: { ok: false, message: v.error ? Logic.clean(v.error) : "Names Wallet couldn't check the claim. Nothing was sent." }
            })
            return
        }
        if (v.check === "ready" && !root.confirm.quoteChecked) {
            root.confirm = Object.assign({}, root.confirm, { needsProver: false, quoteChecked: true })
            var q = Object.assign({}, v.quote || {}, {
                account: root.confirm.destAccount,
                amount_display: root.confirm.amountDisplay
            })
            call("private_claim_check", [String(scheduleId), JSON.stringify(q)], function(chk) {
                if (gen !== root.privateClaimGen || !root.confirm || !root.confirm.isPrivate) return
                if (!chk.ok) {
                    root.confirm = Object.assign({}, root.confirm, {
                        checkingFee: false,
                        checkResult: { covered: false },
                        feeText: "Couldn't check the fee",
                        fee: { ok: false, message: chk.error || "Couldn't check the fee." }
                    })
                    if (v.request) wallet.withdraw(v.request, function() {}, function() {})
                    return
                }
                var parsed = Logic.privateFeeText(chk, root.nativeDecimals, {
                    amount: root.confirm.amount, isToken: root.confirm.isToken, left: root.confirm.left
                })
                root.confirm = Object.assign({}, root.confirm, {
                    checkingFee: false,
                    checkResult: chk,
                    feeText: parsed.fee,
                    disclosure: chk.disclosure || root.confirm.disclosure,
                    fee: { ok: parsed.ok, message: parsed.status, action: parsed.action, alarm: parsed.alarm === true }
                })
                if (!chk.covered || (v.quote && v.quote.refused)) {
                    if (v.request) wallet.withdraw(v.request, function() {}, function() {})
                }
            }, 60000)
        }
    }

    // ── Wallet-folder direct claims (pre_claim_summary -> confirm -> claim_public / claim_private_start) ──

    function beginWalletPublicClaim(s) {
        var isTok = !Logic.isNative(s.token)
        var tokDest = isTok && receiverToken && receiverToken.destAccount ? receiverToken.destAccount : ""
        if (isTok && receiverToken && receiverToken.needsSetup) {
            var tokB58 = Logic.base58Of(s.token_base58 || s.token)
            var ownerB58 = Logic.base58Of(s.beneficiary)
            busy = true
            workingOn = "summary"
            claimCheckStartedAt = Date.now()
            claimCheckLabel = "Checking your token account on the network…"
            call("token_setup_plan", [JSON.stringify({ definition: tokB58, owner: ownerB58, simulate: false })], function(r) {
                busy = false
                workingOn = ""
                claimCheckStartedAt = 0
                claimCheckLabel = ""
                if (!Logic.sameSelection(s, root.selected, root.receiving)) return
                if (!r.ok) { resultAt = "claim"; resultFor = String(s.id); say(Logic.mapAlreadyPendingError(r.error || "Couldn't check your token account.", ownerB58), true); return }
                // Resume safely: if the fixed account already exists on chain, go straight to the claim.
                if (r.ready === true && r.account) {
                    var prevSetup = setupDone && setupDone.id === String(s.id)
                        ? { label: setupDone.tokenLabel || r.symbol || r.name || Logic.short(tokB58), tx: setupDone.tx || "", account: r.account }
                        : null
                    startWalletPublicClaimSummary(s, "Public/" + r.account, r.account, prevSetup)
                    return
                }
                confirm = Logic.walletAtaSetupConfirmBeforeFee(s, r, { tokB58: tokB58, ownerB58: ownerB58 })
                publicFeeGen += 1
                var feeGen = publicFeeGen
                call("token_setup_plan", [JSON.stringify({ definition: tokB58, owner: ownerB58, simulate: true })], function(q) {
                    if (feeGen !== root.publicFeeGen || !root.confirm || !root.confirm.walletSigner || !root.confirm.needsAtaSetup || String(root.confirm.id) !== String(s.id)) return
                    if (q && q.ok && q.ready === true && q.account) {
                        var prevSetup2 = setupDone && setupDone.id === String(s.id)
                            ? { label: setupDone.tokenLabel || q.symbol || q.name || Logic.short(tokB58), tx: setupDone.tx || "", account: q.account }
                            : null
                        startWalletPublicClaimSummary(s, "Public/" + q.account, q.account, prevSetup2)
                        return
                    }
                    root.confirm = Logic.walletAtaSetupConfirmAfterFee(root.confirm, q, ownerB58)
                }, 120000)
            }, 60000)
            return
        }
        startWalletPublicClaimSummary(s, "", tokDest, null)
    }

    function startWalletPublicClaimSummary(s, toArg, tokDest, setupJustDone, afterFast) {
        var targetArg = String(toArg || "")
        busy = true
        workingOn = "summary"
        claimCheckStartedAt = Date.now()
        claimCheckLabel = "Checking the claim on the network…"
        call("pre_claim_summary", [Logic.scheduleArg(s), JSON.stringify({ target: targetArg, simulate: false })], function(r) {
            busy = false
            workingOn = ""
            claimCheckStartedAt = 0
            claimCheckLabel = ""
            if (!Logic.sameSelection(s, root.selected, root.receiving)) {
                if (afterFast) afterFast()
                return
            }
            if (!r.ok || !r.summary) {
                resultAt = "claim"; resultFor = String(s.id)
                say(Logic.mapAlreadyPendingError(r.error || "Couldn't check this claim.", s.beneficiary), true)
                if (afterFast) afterFast()
                return
            }
            if (Logic.shouldClearClaimCheckStatus(resultLine, resultBad)) say("")
            var sum = r.summary
            var tokLabel = sum.token_name || (s.tokenLabel || "")
            var justDone = setupJustDone || (setupDone && setupDone.id === String(s.id)
                ? { label: setupDone.tokenLabel || tokLabel, tx: setupDone.tx || "", account: setupDone.account || tokDest || "" }
                : null)
            confirm = Logic.walletPublicConfirmBeforeFee(s, sum, {
                toArg: targetArg,
                tokDest: tokDest,
                setupJustDone: justDone,
                receiverToken: receiverToken
            })
            if (confirm.checkingFee) {
                publicFeeGen += 1
                var feeGen = publicFeeGen
                call("pre_claim_summary", [Logic.scheduleArg(s), targetArg], function(q) {
                    if (feeGen !== root.publicFeeGen || !root.confirm || !root.confirm.walletSigner || root.confirm.isPrivate || root.confirm.needsHolding || String(root.confirm.id) !== String(s.id)) return
                    if (q && q.ok) root.seenFees = Logic.rememberFee(root.seenFees, root.info ? root.info.network : null, "claim", "", Logic.claimFeeSeen(s, q.summary))
                    root.confirm = Logic.walletPublicConfirmAfterFee(root.confirm, q, root.nativeDecimals, s.beneficiary)
                }, 120000)
            }
            if (afterFast) afterFast()
        }, 60000)
    }

    function recheckOpenAtaSheet() {
        if (!confirm || !confirm.needsAtaSetup || !confirm.walletSigner || !selected) return
        if (walletSendJob !== null && walletSendJob.kind === "add_token") return
        var c = confirm
        var s = selected
        if (String(c.id) !== String(s.id)) return
        call("token_setup_plan", [JSON.stringify({ definition: c.tokenBase58, owner: c.ownerBase58 })], function(r) {
            if (!root.confirm || !root.confirm.needsAtaSetup || String(root.confirm.id) !== String(s.id)) return
            if (!r.ok) {
                if (root.confirm.pendingAlreadyLine) pendingAtaRecheckTimer.restart()
                return
            }
            if (r.ready === true && r.account) {
                pendingAtaRecheckTimer.stop()
                if (Logic.shouldClearClaimCheckStatus(resultLine, resultBad)) say("")
                var label = (c.offer && c.offer.label) || c.tokenName || Logic.short(c.tokenBase58)
                var prevTx = (setupDone && setupDone.id === String(s.id) && setupDone.tx) ? setupDone.tx : ""
                setupDone = { id: String(s.id), tokenLabel: label, tx: prevTx, account: r.account, line: Logic.setupDoneLine(Logic.short(r.account), label) }
                startWalletPublicClaimSummary(s, "Public/" + r.account, r.account, { label: label, tx: prevTx, account: r.account }, function() {
                    readAccounts()
                    readTokenHoldings()
                })
                return
            }
            if (root.confirm.checkingFee) {
                if (root.confirm.pendingAlreadyLine) pendingAtaRecheckTimer.restart()
                return
            }
            var mergedPlan = r
            if (root.confirm.plan && root.confirm.plan.fee_simulated === true && r.fee_simulated !== true) {
                mergedPlan = Object.assign({}, r, {
                    setup_fee: root.confirm.plan.setup_fee,
                    setup_fee_display: root.confirm.plan.setup_fee_display,
                    setup_reserve: root.confirm.plan.setup_reserve,
                    setup_reserve_display: root.confirm.plan.setup_reserve_display,
                    fee_simulated: true,
                    revert_reason: root.confirm.plan.revert_reason,
                    covered: root.confirm.plan.covered,
                    short_by: root.confirm.plan.short_by,
                    short_by_display: root.confirm.plan.short_by_display
                })
            }
            var offer = Logic.ataSetupSheetOffer(mergedPlan)
            root.confirm = Object.assign({}, root.confirm, {
                plan: mergedPlan,
                offer: offer,
                feePayer: mergedPlan.fee_payer || root.confirm.feePayer,
                feeText: offer.feeLine,
                fee: { ok: offer.canProceed, message: offer.shortfallLine }
            })
            if (root.confirm.pendingAlreadyLine) pendingAtaRecheckTimer.restart()
        }, 60000)
    }
    Timer { id: pendingAtaRecheckTimer; interval: 15000; repeat: false; onTriggered: root.recheckOpenAtaSheet() }

    function closePendingSheet() {
        pendingAtaRecheckTimer.stop()
        var closedSid = confirm ? String(confirm.id || "") : ""
        var keepNamesSent = claimRequest !== null && Logic.isSentWaiting(claimRequest)
        var sentTx = keepNamesSent ? Logic.requestTx(claimRequest) : ""
        var sentLine = keepNamesSent ? Logic.sentWaitingLine(claimRequest) : ""
        confirm = null
        if (keepNamesSent && claimRequest && claimRequest.resumed) {
            claimRequest = Object.assign({}, claimRequest, { resumed: false })
        }
        if (keepNamesSent && sentLine !== "") {
            resultAt = "claim"
            resultFor = closedSid
            say(sentLine, false, "", false, sentTx, true)
        } else if (resultBad) {
            say("")
        }
        readChain(true)
    }

    function confirmWalletAtaSetup(c) {
        if (!c || !c.tokenBase58) return
        var sid = String(c.id || "")
        var label = (c.offer && c.offer.label) || c.tokenName || Logic.short(c.tokenBase58)
        say("")
        if (confirm && String(confirm.id) === sid && confirm.pendingAlreadyLine) {
            confirm = Object.assign({}, confirm, { pendingAlreadyLine: "" })
        }
        startWalletSend("add_token", { definition: c.tokenBase58, owner: c.ownerBase58 || "", schedule_id: sid }, {
            workingOn: "setup",
            resultAt: "claim",
            resultFor: sid,
            scheduleId: sid,
            signer: c.feePayer || c.ownerBase58 || "",
            definition: c.tokenBase58,
            owner: c.ownerBase58 || "",
            account: c.ataAccount || "",
            tokenLabel: label,
            fallbackError: "Couldn't set up your " + label + " account.",
            onDone: function(r) {
                pendingAtaRecheckTimer.stop()
                var acct = r.account || c.ataAccount || ""
                var tx = (r.tx && r.tx.hash ? String(r.tx.hash) : "") || (r.tx_hash ? String(r.tx_hash) : "")
                confirm = null
                setupDone = { id: sid, tokenLabel: label, tx: tx, account: acct, line: Logic.setupDoneLine(acct ? Logic.short(acct) : "your fixed account", label) }
                say("Set up your " + label + " account" + (acct ? " (" + Logic.short(acct) + ")" : "") + Logic.txFeeSuffix(r, root.nativeDecimals) + (tx ? " · transaction " + Logic.short(tx) : "") + ". Checking the claim…", false, "", false, tx, true)
                invalidateReceiverDest(true)
                if (root.selected && String(root.selected.id) === sid) {
                    startWalletPublicClaimSummary(root.selected, acct ? ("Public/" + acct) : "", acct, { label: label, tx: tx, account: acct }, function() {
                        readAccounts()
                        readTokenHoldings()
                    })
                } else {
                    readAccounts()
                    readTokenHoldings()
                }
            },
            onFailed: function(r) {
                var rawErr = (r && r.error) || ("Couldn't set up your " + label + " account.")
                var parsedPending = Logic.parseAlreadyPendingError(rawErr, (r && r.pending_account) || c.feePayer || c.ownerBase58 || "")
                if ((r && r.already_pending === true) || parsedPending) {
                    var waitMsg = parsedPending ? parsedPending.message : Logic.mapAlreadyPendingError(rawErr, c.feePayer || c.ownerBase58 || "")
                    if (root.confirm && String(root.confirm.id) === sid) {
                        root.confirm = Object.assign({}, root.confirm, { pendingAlreadyLine: waitMsg })
                        pendingAtaRecheckTimer.restart()
                    } else {
                        say(waitMsg, false)
                    }
                    return
                }
                say(rawErr, true, "", false, "", true)
            }
        })
    }

    function beginWalletPrivateClaim(s, privateAccount) {
        busy = true
        workingOn = "summary"
        claimCheckStartedAt = Date.now()
        claimCheckLabel = "Checking the claim on the network…"
        call("pre_claim_summary", [Logic.scheduleArg(s), JSON.stringify({ target: privateAccount, simulate: false })], function(r) {
            busy = false
            workingOn = ""
            claimCheckStartedAt = 0
            claimCheckLabel = ""
            if (!Logic.sameSelection(s, root.selected, root.receiving)) return
            if (!r.ok || !r.summary) { resultAt = "claim"; resultFor = String(s.id); say(Logic.mapAlreadyPendingError(r.error || "Couldn't check this private claim.", s.beneficiary), true); return }
            if (Logic.shouldClearClaimCheckStatus(resultLine, resultBad)) say("")
            confirm = Logic.walletPrivateConfirmBeforeFee(s, r.summary, privateAccount)
            if (confirm.checkingFee) {
                privateClaimGen += 1
                var pGen = privateClaimGen
                call("pre_claim_summary", [Logic.scheduleArg(s), privateAccount], function(q) {
                    if (pGen !== root.privateClaimGen || !root.confirm || !root.confirm.walletSigner || !root.confirm.isPrivate || String(root.confirm.id) !== String(s.id)) return
                    root.confirm = Logic.walletPrivateConfirmAfterFee(root.confirm, q, root.nativeDecimals, root.names, s.beneficiary)
                }, 120000)
            }
        }, 60000)
    }

    function refreshAfterWalletWrite() {
        loading = true
        listStale = true
        invalidateReceiverDest(true)
        readChain(true)
    }

    function applyImmediateClaimUpdate(sid, claimRes) {
        if (!sid) return
        listGen += 1
        schedules = Logic.applyClaimResultToSchedules(schedules, sid, claimRes, root.nativeDecimals)
        newFound = Logic.pruneNewFound(newFound, schedules, hasSigner, activeSignerAccounts)
        var acted = findById(recipientSchedules, sid)
        if (acted) pickQuietly(function() { recipientId = acted.id })
    }

    /// Start any wallet-folder send (`create`, `claim`, `cancel`, `make_irrevocable`,
    /// `signal_milestone`, `transfer`, `add_token`) in the background and poll with backoff up to
    /// 15 s (never giving up once a transaction hash has been submitted).
    function startWalletSend(kind, argsObj, meta) {
        var m = meta || {}
        var startSentAt = Date.now()
        resultAt = m.resultAt || ""
        resultFor = m.resultFor || ""
        lastDetail = ""
        say("")
        busy = true
        workingOn = m.workingOn || kind
        walletSendTokenSeq += 1
        var tok = walletSendTokenSeq
        // Show the "Sending… waiting for the network to include it" line at once when the job starts.
        walletSendJob = Logic.initialWalletSendJob(tok, kind, m, startSentAt)
        call("wallet_send_start", [kind, JSON.stringify(argsObj)], function(r) {
            if (!walletSendJob || walletSendJob.token !== tok) return
            if (!r.ok || !r.job) {
                var parsedPending = Logic.parseAlreadyPendingError(r.error, (r && r.pending_account) || m.signer || "")
                if ((r && r.already_pending === true) || parsedPending) {
                    walletSendJob = null
                    busy = false
                    workingOn = ""
                    var waitMsg = parsedPending ? parsedPending.message : Logic.mapAlreadyPendingError(r.error, m.signer || "")
                    if (kind === "add_token" && confirm !== null && confirm.needsAtaSetup) {
                        confirm = Object.assign({}, confirm, { pendingAlreadyLine: waitMsg })
                        pendingAtaRecheckTimer.restart()
                    } else if (m.onFailed) {
                        m.onFailed(Object.assign({}, r, { already_pending: true, error: waitMsg }))
                    } else {
                        say(waitMsg, false)
                    }
                    if (r && r.pending_job) {
                        walletSendResumeChecked = false
                        walletSendResumeTries = 0
                        maybeResumeWalletSend()
                    }
                    return
                }
                if (Logic.walletWriteUnclear(r)) {
                    walletSendJob = Object.assign({}, walletSendJob, {
                        job: "",
                        pendingStart: true,
                        pollNote: Logic.WALLET_SEND_POLL_RETRY_LINE
                    })
                    walletSendPollTimer.interval = Logic.walletSendPollInterval(Date.now() - startSentAt)
                    walletSendPollTimer.restart()
                    return
                }
                walletSendJob = null
                busy = false
                workingOn = ""
                if (kind === "claim") confirm = null
                resultAt = m.resultAt || ""
                resultFor = m.resultFor || ""
                if (m.onFailed) m.onFailed(r)
                else say(Logic.mapAlreadyPendingError(r.error || m.fallbackError || "Couldn't send this transaction.", m.signer || ""), true, "", false, "", true)
                Qt.callLater(root.scrollResultIntoView)
                return
            }
            walletSendJob = Object.assign({}, walletSendJob, {
                job: String(r.job),
                pendingStart: false,
                txHash: r.tx_hash ? String(r.tx_hash) : walletSendJob.txHash,
                signer: r.signer ? String(r.signer) : walletSendJob.signer,
                nonce: r.nonce !== undefined && r.nonce !== null ? Number(r.nonce) : walletSendJob.nonce,
                submittedAt: r.submitted_at ? Number(r.submitted_at) : walletSendJob.submittedAt,
                stepLabel: r.step_label ? String(r.step_label) : walletSendJob.stepLabel,
                pollNote: ""
            })
            walletSendPollTimer.interval = Logic.walletSendPollInterval(Date.now() - walletSendJob.startedAt)
            walletSendPollTimer.restart()
        }, 120000)
    }

    function finishWalletSend(j, next, r) {
        walletSendPollTimer.stop()
        pendingPollInFlight = false
        if (pendingPollDueKind === "send") pendingPollDueKind = ""
        walletSendJob = null
        busy = false
        workingOn = ""
        if (j.kind === "claim") confirm = null
        resultAt = j.resultAt || ""
        resultFor = j.resultFor || ""
        if (j.kind === "claim" && j.scheduleId) {
            var acted = findById(recipientSchedules, j.scheduleId)
            if (acted) pickQuietly(function() { recipientId = acted.id })
        }
        if (next.action === "unknown" || next.action === "giveup") {
            if (j.kind === "add_token") addTokenSheet = null
            say(next.error || Logic.WALLET_WRITE_UNCLEAR_LINE, false, "", false, "", true)
            Qt.callLater(root.scrollResultIntoView)
            refreshAfterWalletWrite()
            return
        }
        var res = next.result || r
        if (next.action === "done" && res && res.ok) {
            if (j.onDone) {
                j.onDone(res, j.sentValues || null)
            } else if (j.kind === "add_token") {
                var acct = (res.account || j.account || "")
                var tx = (res.tx && res.tx.hash ? String(res.tx.hash) : "") || (res.tx_hash ? String(res.tx_hash) : "") || (j.txHash || "")
                var label = res.symbol || res.name || j.tokenLabel || (res.definition ? Logic.short(res.definition) : "token")
                var sid = j.scheduleId || (confirm && confirm.needsAtaSetup ? String(confirm.id) : "")
                addTokenSheet = null
                if (sid !== "") {
                    setupDone = { id: sid, tokenLabel: label, tx: tx, account: acct, line: Logic.setupDoneLine(acct ? Logic.short(acct) : "your fixed account", label) }
                }
                say("Your " + label + " account is set up" + Logic.txFeeSuffix(res, root.nativeDecimals) + (tx ? " · transaction " + Logic.short(tx) : "") + ".", false, "", false, tx, true)
                if (((confirm !== null && confirm.needsAtaSetup) || sid !== "") && root.selected && (sid === "" || String(root.selected.id) === sid)) {
                    startWalletPublicClaimSummary(root.selected, acct ? ("Public/" + acct) : "", acct, { label: label, tx: tx, account: acct }, function() {
                        readAccounts()
                        readTokenHoldings()
                    })
                } else {
                    readAccounts()
                    readTokenHoldings()
                }
            } else if (j.kind === "claim") {
                var claimTx = (res.tx && res.tx.hash ? String(res.tx.hash) : "") || (res.tx_hash ? String(res.tx_hash) : "") || (j.txHash || "")
                applyImmediateClaimUpdate(j.scheduleId, res)
                say("Claimed" + (res.amount_display ? " " + res.amount_display : "") + Logic.txFeeSuffix(res, root.nativeDecimals) + (claimTx ? " · transaction " + Logic.short(claimTx) : "") + ".", false, "", false, claimTx, true)
            } else {
                var tx = (res.tx && res.tx.hash ? String(res.tx.hash) : "") || (res.tx_hash ? String(res.tx_hash) : "") || (j.txHash || "")
                say("Transaction confirmed" + Logic.txFeeSuffix(res, root.nativeDecimals) + (tx ? " · transaction " + Logic.short(tx) : "") + ".", false, "", false, tx, true)
            }
            Qt.callLater(root.scrollResultIntoView)
            refreshAfterWalletWrite()
        } else {
            if (res && res.detail) lastDetail = String(res.detail)
            var rawErr = (res && res.error) || next.error || j.fallbackError || "The transaction failed."
            var parsedPending = Logic.parseAlreadyPendingError(rawErr, (res && res.pending_account) || j.signer || "")
            if (next.alreadyPending || (res && res.already_pending === true) || parsedPending) {
                var waitMsg = parsedPending ? parsedPending.message : Logic.mapAlreadyPendingError(rawErr, j.signer || "")
                if (j.kind === "add_token" && confirm !== null && confirm.needsAtaSetup) {
                    confirm = Object.assign({}, confirm, { pendingAlreadyLine: waitMsg })
                    pendingAtaRecheckTimer.restart()
                } else {
                    say(waitMsg, false)
                }
                Qt.callLater(root.scrollResultIntoView)
                return
            }
            if (!j.txHash && Logic.walletWriteUnclear(res)) {
                if (j.kind === "add_token") addTokenSheet = null
                say(Logic.WALLET_WRITE_UNCLEAR_LINE, false, "", false, "", true)
            } else if (j.onFailed) {
                j.onFailed(res)
            } else {
                say(Logic.mapAlreadyPendingError(rawErr, j.signer || ""), true, "", false, "", true)
            }
            Qt.callLater(root.scrollResultIntoView)
            refreshAfterWalletWrite()
        }
    }

    function maybeResumeWalletSend() {
        if (walletSendResumeChecked || walletSendResumeInFlight || walletSendJob !== null) return
        walletSendResumeInFlight = true
        walletSendResumeTimer.stop()
        call("wallet_send_status", [""], function(r) {
            walletSendResumeInFlight = false
            if (walletSendJob !== null) { walletSendResumeChecked = true; return }
            var st = r && r.ok ? String(r.state || "") : ""
            if (r && r.ok && (st === "running" || st === "done" || st === "failed" || st === "idle")) {
                walletSendResumeChecked = true
                walletSendResumeTries = 0
                pollDetachedSends()
                if (st === "idle") return
                var kind = String(r.kind || "")
                var sid = r.schedule_id !== undefined && r.schedule_id !== null ? String(r.schedule_id) : ""
                if (st === "done" || st === "failed") {
                    var next = Logic.walletSendPollAction(r, 0, !!(r.tx_hash && String(r.tx_hash).trim() !== ""))
                    finishWalletSend({
                        kind: kind,
                        resultAt: kind === "claim" || kind === "add_token" ? "claim" : "",
                        resultFor: sid,
                        scheduleId: sid,
                        txHash: r.tx_hash ? String(r.tx_hash) : "",
                        signer: r.signer ? String(r.signer) : "",
                        definition: r.definition ? String(r.definition) : "",
                        account: r.account ? String(r.account) : "",
                        tokenLabel: r.token_label ? String(r.token_label) : "",
                        sentValues: null,
                        onDone: null,
                        onFailed: null,
                        fallbackError: "The transaction failed."
                    }, next, r)
                    return
                }
                if (!r.job) return
                var elapsed = Number(r.elapsed_ms) || 0
                var startedAt = elapsed > 0 ? Math.max(1, Date.now() - elapsed) : (Number(r.started_ms) || Date.now())
                var rAt = kind === "create" ? "create" : (kind === "claim" ? "claim" : (kind === "transfer" ? "transfer" : (kind === "add_token" ? (sid !== "" ? "claim" : "settings") : "manage")))
                var wOn = kind === "create" ? "create" : (kind === "claim" ? "claim" : (kind === "transfer" ? "transfer" : (kind === "cancel" ? ("cancel:" + sid) : (kind === "make_irrevocable" ? ("irrevocable:" + sid) : kind))))
                walletSendTokenSeq += 1
                walletSendJob = {
                    token: walletSendTokenSeq,
                    job: String(r.job),
                    pendingStart: false,
                    kind: kind,
                    workingOn: wOn,
                    resultAt: rAt,
                    resultFor: kind === "create" ? "" : sid,
                    scheduleId: sid,
                    startedAt: startedAt,
                    startSentAt: startedAt,
                    stepLabel: String(r.step_label || ""),
                    txHash: r.tx_hash ? String(r.tx_hash) : "",
                    signer: r.signer ? String(r.signer) : "",
                    nonce: r.nonce !== undefined && r.nonce !== null ? Number(r.nonce) : null,
                    submittedAt: Number(r.submitted_at) || 0,
                    includedBlock: r.included_block !== undefined && r.included_block !== null ? Number(r.included_block) : 0,
                    confirmations: r.confirmations !== undefined && r.confirmations !== null ? Number(r.confirmations) : 0,
                    finalityDepth: Number(r.finality_depth) > 0 ? Number(r.finality_depth) : Logic.TX_FINALITY_DEPTH,
                    reorgedFrom: r.reorged_from !== undefined && r.reorged_from !== null ? Number(r.reorged_from) : 0,
                    definition: r.definition ? String(r.definition) : "",
                    owner: r.owner ? String(r.owner) : "",
                    account: r.account ? String(r.account) : "",
                    tokenLabel: r.token_label ? String(r.token_label) : "",
                    pollNote: "",
                    pollFailures: 0,
                    idleHits: 0,
                    sentValues: null,
                    onDone: null,
                    onFailed: null,
                    fallbackError: "The transaction failed."
                }
                busy = true
                workingOn = wOn
                walletSendPollTimer.interval = Logic.walletSendPollInterval(Date.now() - startedAt)
                walletSendPollTimer.restart()
                return
            }
            if (r && r.missing === true) { walletSendResumeChecked = true; return }
            walletSendResumeTries += 1
            if (walletSendResumeTries <= 12 && walletFolderMode) walletSendResumeTimer.restart()
        }, 60000)
    }
    Timer { id: walletSendResumeTimer; interval: 5000; repeat: false; onTriggered: root.maybeResumeWalletSend() }

    function pollWalletSend() {
        if (!walletSendJob) { walletSendPollTimer.stop(); pendingPollInFlight = false; if (pendingPollDueKind === "send") pendingPollDueKind = ""; return }
        if (pendingPollInFlight) return
        pendingPollInFlight = true
        if (pendingPollDueKind === "send") pendingPollDueKind = ""
        var j = walletSendJob
        var arg = j.pendingStart ? "" : j.job
        call("wallet_send_status", [arg], function(r) {
            pendingPollInFlight = false
            if (!walletSendJob || (j.token ? walletSendJob.token !== j.token : walletSendJob.job !== j.job)) { Qt.callLater(root.runNextBackgroundTurn); return }
            if (j.pendingStart) {
                var recovery = Logic.walletSendStartPollAction(r, {
                    startSentAt: j.startSentAt,
                    idleHits: j.idleHits || 0,
                    failures: j.pollFailures || 0,
                    txHash: j.txHash || ""
                }, Date.now())
                if (recovery.action === "running") {
                    var startedAt = recovery.elapsedMs > 0 ? Math.max(1, Date.now() - recovery.elapsedMs) : j.startedAt
                    walletSendJob = Object.assign({}, j, {
                        job: recovery.job,
                        kind: recovery.kind || j.kind,
                        pendingStart: false,
                        startedAt: startedAt,
                        stepLabel: recovery.stepLabel || j.stepLabel || "",
                        txHash: recovery.txHash || j.txHash || "",
                        signer: recovery.signer || j.signer || "",
                        nonce: recovery.nonce !== null && recovery.nonce !== undefined ? recovery.nonce : j.nonce,
                        submittedAt: recovery.submittedAt || j.submittedAt || 0,
                        includedBlock: recovery.includedBlock || 0,
                        confirmations: recovery.confirmations || 0,
                        finalityDepth: recovery.finalityDepth || Logic.TX_FINALITY_DEPTH,
                        reorgedFrom: recovery.reorgedFrom || 0,
                        definition: recovery.definition || j.definition || "",
                        owner: recovery.owner || j.owner || "",
                        account: recovery.account || j.account || "",
                        tokenLabel: recovery.tokenLabel || j.tokenLabel || "",
                        pollNote: "",
                        pollFailures: 0,
                        idleHits: 0
                    })
                    walletSendPollTimer.interval = Logic.walletSendPollInterval(Date.now() - startedAt)
                    walletSendPollTimer.restart()
                    Qt.callLater(root.runNextBackgroundTurn)
                    return
                }
                if (recovery.action === "retry") {
                    walletSendJob = Object.assign({}, j, {
                        pollNote: recovery.note || Logic.WALLET_SEND_POLL_RETRY_LINE,
                        pollFailures: recovery.failures,
                        idleHits: recovery.idleHits
                    })
                    walletSendPollTimer.interval = Logic.walletSendPollInterval(Date.now() - j.startedAt)
                    walletSendPollTimer.restart()
                    Qt.callLater(root.runNextBackgroundTurn)
                    return
                }
                finishWalletSend(j, recovery, r)
                Qt.callLater(root.runNextBackgroundTurn)
                return
            }
            var next = Logic.walletSendPollAction(r, j.pollFailures || 0, !!(j.txHash && String(j.txHash).trim() !== ""))
            if (next.action === "running") {
                var nextStep = next.stepLabel || j.stepLabel || ""
                var nextTx = next.txHash || j.txHash || ""
                var nextSigner = next.signer || j.signer || ""
                var nextNonce = next.nonce !== null && next.nonce !== undefined ? next.nonce : j.nonce
                var nextSub = next.submittedAt || j.submittedAt || 0
                var prevBlk = Number(j.includedBlock) || 0
                var nextBlk = Number(next.includedBlock) || 0
                var nextConf = Number(next.confirmations) || 0
                var nextDepth = Number(next.finalityDepth) > 0 ? Number(next.finalityDepth) : Logic.TX_FINALITY_DEPTH
                var nextReorg = Number(next.reorgedFrom) || 0
                if (j.pollNote || j.pollFailures || nextStep !== (j.stepLabel || "") || nextTx !== (j.txHash || "") || nextSigner !== (j.signer || "") || nextNonce !== j.nonce || nextSub !== (j.submittedAt || 0) || nextBlk !== prevBlk || nextConf !== (Number(j.confirmations) || 0) || nextReorg !== (Number(j.reorgedFrom) || 0)) {
                    var nowWs = Date.now()
                    var wsChanged = nextBlk !== prevBlk || nextConf !== (Number(j.confirmations) || 0)
                    var nextIncAt = nextBlk > 0
                        ? (prevBlk === nextBlk ? (Number(j.includedAt) || nowWs) : nowWs)
                        : 0
                    var nextAdvAt = wsChanged ? nowWs : (Number(j.lastAdvancedAt) || nextIncAt || nextSub || j.startedAt || 0)
                    walletSendJob = Object.assign({}, j, {
                        stepLabel: nextStep,
                        txHash: nextTx,
                        signer: nextSigner,
                        nonce: nextNonce,
                        submittedAt: nextSub,
                        includedBlock: nextBlk,
                        includedAt: nextIncAt,
                        lastAdvancedAt: nextAdvAt,
                        confirmations: nextConf,
                        finalityDepth: nextDepth,
                        reorgedFrom: nextReorg,
                        definition: next.definition || j.definition || "",
                        owner: next.owner || j.owner || "",
                        account: next.account || j.account || "",
                        tokenLabel: next.tokenLabel || j.tokenLabel || "",
                        pollNote: "",
                        pollFailures: 0
                    })
                }
                if (next.refreshNeeded || (prevBlk > 0 && nextBlk === 0)) {
                    readChain(true)
                }
                walletSendPollTimer.interval = Logic.walletSendPollInterval(Date.now() - j.startedAt)
                walletSendPollTimer.restart()
                Qt.callLater(root.runNextBackgroundTurn)
                return
            }
            if (next.action === "retry") {
                walletSendJob = Object.assign({}, j, {
                    pollNote: next.note || Logic.WALLET_SEND_POLL_RETRY_LINE,
                    pollFailures: (j.pollFailures || 0) + 1
                })
                walletSendPollTimer.interval = Logic.walletSendPollInterval(Date.now() - j.startedAt)
                walletSendPollTimer.restart()
                Qt.callLater(root.runNextBackgroundTurn)
                return
            }
            finishWalletSend(j, next, r)
            Qt.callLater(root.runNextBackgroundTurn)
        }, 15000)
    }
    Timer { id: walletSendPollTimer; interval: 3000; repeat: false; onTriggered: root.requestPendingPoll("send") }

    function confirmWalletPublicClaim(c) {
        var sid = String(c.id || "")
        var args = c.to ? { id: sid, to: c.to } : { id: sid }
        startWalletSend("claim", args, {
            workingOn: "claim",
            resultAt: "claim",
            resultFor: sid,
            scheduleId: sid,
            signer: c.feePayer || "",
            fallbackError: "Couldn't claim.",
            onDone: function(r) {
                var tx = (r.tx && r.tx.hash ? String(r.tx.hash) : "") || (r.tx_hash ? String(r.tx_hash) : "")
                setupDone = null
                applyImmediateClaimUpdate(sid, Object.assign({}, r, { fallbackAmount: c.amount || "" }))
                say("Claimed " + (r.amount_display || c.amountDisplay || "") + Logic.txFeeSuffix(r, root.nativeDecimals) + (tx ? " · transaction " + Logic.short(tx) : "") + ".", false,
                    Logic.nextLine("claim", { toLabel: Logic.claimResultToLabel(c, root.names), native: c.isToken === false, allClaimed: !!c.allClaimed }), false, tx, true)
            }
        })
    }

    function confirmWalletPrivateClaim() {
        if (!confirm || !confirm.walletSigner || !confirm.isPrivate || confirm.checkingFee || !confirm.fee.ok) return
        var c = confirm
        var sid = String(c.id || "")
        resultAt = "claim"
        resultFor = sid
        lastDetail = ""
        busy = true
        workingOn = "claim"
        call("claim_private_start", [sid, c.destAccount], function(r) {
            if (!r.ok || !r.job) {
                if (Logic.walletWriteUnclear(r)) {
                    confirm = null
                    call("claim_private_status", [""], function(st) {
                        if (st.ok && st.status === "running" && st.job) {
                            var elapsed = Number(st.elapsed_ms) || 0
                            walletPrivateJob = {
                                job: String(st.job),
                                scheduleId: sid,
                                amountDisplay: c.amountDisplay || "",
                                isToken: !!c.isToken,
                                allClaimed: !!c.allClaimed,
                                startedAt: elapsed > 0 ? Math.max(1, Date.now() - elapsed) : Date.now(),
                                pollNote: "",
                                pollFailures: 0
                            }
                            walletPrivatePollTimer.restart()
                            return
                        }
                        busy = false
                        workingOn = ""
                        say(Logic.WALLET_WRITE_UNCLEAR_LINE, false, "", false, "", true)
                        refresh()
                    }, 30000)
                    return
                }
                busy = false
                workingOn = ""
                say(r.error || "Couldn't start the private claim.", true, "", false, "", true)
                return
            }
            walletPrivateJob = {
                job: String(r.job),
                scheduleId: sid,
                amountDisplay: c.amountDisplay || "",
                isToken: !!c.isToken,
                allClaimed: !!c.allClaimed,
                startedAt: Date.now(),
                pollNote: "",
                pollFailures: 0
            }
            walletPrivatePollTimer.restart()
        }, 60000)
    }

    function maybeResumeWalletPrivateClaim() {
        if (walletProvingResumeChecked || walletProvingResumeInFlight || walletPrivateJob !== null) return
        walletProvingResumeInFlight = true
        walletProvingResumeTimer.stop()
        call("claim_private_status", [""], function(r) {
            walletProvingResumeInFlight = false
            if (walletPrivateJob !== null) { walletProvingResumeChecked = true; return }
            var st = r && r.ok ? String(r.status || "") : ""
            if (r && r.ok && (st === "running" || st === "done" || st === "failed" || st === "idle")) {
                walletProvingResumeChecked = true
                walletProvingResumeTries = 0
                if (st === "idle") return
                var sid = r.schedule_id !== undefined && r.schedule_id !== null ? String(r.schedule_id) : ""
                if (st === "done") {
                    resultAt = ""
                    resultFor = ""
                    var tx = r.tx_hash ? String(r.tx_hash) : (r.tx && r.tx.hash ? String(r.tx.hash) : "")
                    applyImmediateClaimUpdate(sid, r)
                    say("Claimed " + (r.amount_display || "") + " privately" + (tx ? " · transaction " + Logic.short(tx) : "") + ".", false,
                        Logic.nextLine("claim", { isPrivate: true, native: true, allClaimed: false }), false, tx, true)
                    refreshAfterWalletWrite()
                    return
                }
                if (st === "failed") {
                    resultAt = ""
                    resultFor = ""
                    if (r.detail) lastDetail = String(r.detail)
                    if (Logic.walletWriteUnclear(r)) say(Logic.WALLET_WRITE_UNCLEAR_LINE, false, "", false, "", true)
                    else say(r.error || "The private claim failed.", true, "", false, "", true)
                    refreshAfterWalletWrite()
                    return
                }
                if (!r.job) return
                var elapsed = Number(r.elapsed_ms) || 0
                var startedAt = elapsed > 0 ? Math.max(1, Date.now() - elapsed) : (Number(r.started_ms) || Date.now())
                walletPrivateJob = {
                    job: String(r.job),
                    scheduleId: sid,
                    amountDisplay: "",
                    isToken: false,
                    allClaimed: false,
                    startedAt: startedAt,
                    txHash: r.tx_hash ? String(r.tx_hash) : "",
                    includedBlock: r.included_block !== undefined && r.included_block !== null ? Number(r.included_block) : 0,
                    confirmations: r.confirmations !== undefined && r.confirmations !== null ? Number(r.confirmations) : 0,
                    finalityDepth: Number(r.finality_depth) > 0 ? Number(r.finality_depth) : Logic.TX_FINALITY_DEPTH,
                    reorgedFrom: r.reorged_from !== undefined && r.reorged_from !== null ? Number(r.reorged_from) : 0,
                    pollNote: "",
                    pollFailures: 0
                }
                busy = true
                workingOn = "claim"
                if (sid !== "") root.recipientId = sid
                walletPrivatePollTimer.restart()
                return
            }
            if (r && r.missing === true) { walletProvingResumeChecked = true; return }
            walletProvingResumeTries += 1
            if (walletProvingResumeTries <= 12 && walletFolderMode) walletProvingResumeTimer.restart()
        }, 60000)
    }
    Timer { id: walletProvingResumeTimer; interval: 5000; repeat: false; onTriggered: root.maybeResumeWalletPrivateClaim() }

    function pollWalletPrivateClaim() {
        if (!walletPrivateJob) { walletPrivatePollTimer.stop(); pendingPollInFlight = false; if (pendingPollDueKind === "private") pendingPollDueKind = ""; return }
        if (pendingPollInFlight) return
        pendingPollInFlight = true
        if (pendingPollDueKind === "private") pendingPollDueKind = ""
        var j = walletPrivateJob
        call("claim_private_status", [j.job], function(r) {
            pendingPollInFlight = false
            if (!walletPrivateJob || walletPrivateJob.job !== j.job) { Qt.callLater(root.runNextBackgroundTurn); return }
            var next = Logic.walletClaimPollAction(r, j.pollFailures || 0)
            if (next.action === "running") {
                var nextTx = next.txHash || (r.tx_hash ? String(r.tx_hash) : (j.txHash || ""))
                var prevPBlk = Number(j.includedBlock) || 0
                var nextPBlk = Number(next.includedBlock) || 0
                var nextPConf = Number(next.confirmations) || 0
                var nextPDepth = Number(next.finalityDepth) > 0 ? Number(next.finalityDepth) : Logic.TX_FINALITY_DEPTH
                var nextPReorg = Number(next.reorgedFrom) || 0
                if (j.pollNote || j.pollFailures || nextTx !== (j.txHash || "") || nextPBlk !== prevPBlk || nextPConf !== (Number(j.confirmations) || 0) || nextPReorg !== (Number(j.reorgedFrom) || 0)) {
                    var nowWp = Date.now()
                    var wpChanged = nextPBlk !== prevPBlk || nextPConf !== (Number(j.confirmations) || 0)
                    var nextPIncAt = nextPBlk > 0
                        ? (prevPBlk === nextPBlk ? (Number(j.includedAt) || nowWp) : nowWp)
                        : 0
                    var nextPAdvAt = wpChanged ? nowWp : (Number(j.lastAdvancedAt) || nextPIncAt || j.startedAt || 0)
                    walletPrivateJob = Object.assign({}, j, {
                        txHash: nextTx,
                        includedBlock: nextPBlk,
                        includedAt: nextPIncAt,
                        lastAdvancedAt: nextPAdvAt,
                        confirmations: nextPConf,
                        finalityDepth: nextPDepth,
                        reorgedFrom: nextPReorg,
                        pollNote: "",
                        pollFailures: 0
                    })
                }
                if (next.refreshNeeded || (prevPBlk > 0 && nextPBlk === 0)) {
                    readChain(true)
                }
                walletPrivatePollTimer.restart()
                Qt.callLater(root.runNextBackgroundTurn)
                return
            }
            if (next.action === "retry") {
                walletPrivateJob = Object.assign({}, j, {
                    pollNote: next.note || Logic.WALLET_POLL_RETRY_LINE,
                    pollFailures: (j.pollFailures || 0) + 1
                })
                walletPrivatePollTimer.restart()
                Qt.callLater(root.runNextBackgroundTurn)
                return
            }
            walletPrivatePollTimer.stop()
            walletPrivateJob = null
            busy = false
            workingOn = ""
            confirm = null
            resultAt = "claim"
            resultFor = j.scheduleId
            if (next.action === "giveup") {
                say(next.error || Logic.WALLET_WRITE_UNCLEAR_LINE, false, "", false, "", true)
                refreshAfterWalletWrite()
                Qt.callLater(root.runNextBackgroundTurn)
                return
            }
            if (next.action === "done") {
                var tx = r.tx_hash ? String(r.tx_hash) : (r.tx && r.tx.hash ? String(r.tx.hash) : "")
                setupDone = null
                applyImmediateClaimUpdate(j.scheduleId, r)
                say("Claimed " + (r.amount_display || j.amountDisplay || "") + " privately" + Logic.txFeeSuffix(r, root.nativeDecimals) + (tx ? " · transaction " + Logic.short(tx) : "") + ".", false,
                    Logic.nextLine("claim", { isPrivate: true, native: !j.isToken, allClaimed: !!j.allClaimed }), false, tx, true)
                refreshAfterWalletWrite()
            } else {
                if (r.detail) lastDetail = String(r.detail)
                if (Logic.walletWriteUnclear(r)) {
                    say(Logic.WALLET_WRITE_UNCLEAR_LINE, false, "", false, "", true)
                } else {
                    say(next.error || r.error || "The private claim failed.", true, "", false, "", true)
                }
                refreshAfterWalletWrite()
            }
            Qt.callLater(root.runNextBackgroundTurn)
        }, 30000)
    }
    Timer { id: walletPrivatePollTimer; interval: 2000; repeat: false; onTriggered: root.requestPendingPoll("private") }

    /// The module builds the claim call; the person sees it here, then approves it in their
    /// wallet. Claims go to the schedule's (public) beneficiary account, or (0.9.3) to another of
    /// the person's shared public accounts (`claimDest` "Public/<base58>"): the beneficiary still
    /// signs, and a holding set-up that account needs is approved by that account.
    function beginClaim() {
        var s = selected
        if (!s) return
        resultAt = "claim"
        resultFor = String(s.id)
        lastDetail = ""
        if (Logic.isActionBlockedByDetached(root.detachedWalletSends.concat(root.detachedNamesActions), "claim", s.id, s.address_base58 || s.address)) {
            say(Logic.DETACHED_ACTION_BLOCKED_LINE, true)
            return
        }
        say("")
        if (isWalletSigner()) { beginWalletPublicClaim(s); return }
        // A token schedule is claimed publicly only through Names Wallet 0.21 or later.
        var tokenProblem = Logic.tokenWriteProblem(wallet.features, !Logic.isNative(s.token), "claim")
        if (tokenProblem !== "") { say(tokenProblem, true); return }
        var to = claimDest.indexOf("Public/") === 0 ? claimDest : ""
        busy = true
        workingOn = "summary"
        claimCheckStartedAt = Date.now()
        claimCheckLabel = "Checking the fee on the network…"
        readChain()
        var built = function(r) {
            busy = false
            workingOn = ""
            claimCheckStartedAt = 0
            claimCheckLabel = ""
            // Vt1 item 3: another row or tab was chosen meanwhile: this answer isn't shown under it.
            if (!Logic.sameSelection(s, root.selected, root.receiving)) return
            if (!r.ok) { resultAt = "claim"; resultFor = String(s.id); say(r.error, true); return }
            if (Logic.shouldClearClaimCheckStatus(resultLine, resultBad)) say("")
            // Built for the Vest program the schedule lives in (an earlier deployment's own), or not sent.
            var otherProgram = Logic.callProgramProblem(r, s)
            if (otherProgram !== "") { resultAt = "claim"; resultFor = String(s.id); say(otherProgram, true); return }
            var resolved = Logic.namesClaimDestination(r, to, s.beneficiary, receiverToken)
            var dest = resolved.destAccount
            var amtDisp = Logic.trimModuleDisplayAmount(r.amount_display, s.decimals)
            // No holding of the token yet: offer one-sheet fixed account set-up first; claim follows once it lands.
            if (r.needs_holding === true) {
                if (r.needs_ata === true) {
                    var ataOffer = Logic.ataSetupSheetOffer({
                        signer: "names",
                        tokenName: r.token_name,
                        tokenBase58: r.token_base58,
                        ataAccount: r.ata_account,
                        feeDisplay: r.setup_fee_display,
                        reserveDisplay: r.setup_reserve_display,
                        fee_simulated: false,
                        feePayer: Logic.base58Of(s.beneficiary),
                        covered: true
                    })
                    confirm = { id: String(s.id), isPrivate: false, isToken: true, needsHolding: true, needsAtaSetup: true, setup: r.setup,
                                tokenBase58: r.token_base58 || "", ataAccount: r.ata_account || "", ataFallback: "",
                                offer: ataOffer, snapshot: Logic.scheduleSnapshot(s), names: r, amountDisplay: amtDisp,
                                destAccount: r.ata_account || dest, to: r.to || to, approveAs: r.caller_hex || s.beneficiary,
                                feePayer: r.caller_hex || s.beneficiary, feeText: ataOffer.feeLine,
                                fee: { ok: true, message: "Names Wallet confirms the exact network fee before you approve." } }
                    return
                }
                confirm = { id: String(s.id), isPrivate: false, needsHolding: true, setup: r.setup,
                            offer: to !== "" ? Logic.holdingSetupOfferFor(r, Logic.labelled(dest, root.names)) : Logic.holdingSetupOffer(r),
                            snapshot: Logic.scheduleSnapshot(s), names: r, amountDisplay: amtDisp, destAccount: dest,
                            to: to, approveAs: to !== "" ? dest : "", feePayer: dest,
                            fee: { ok: true, message: "Names Wallet shows the network fee before you approve; it is paid from this account." } }
                return
            }
            var payer = r.caller_hex || s.beneficiary
            publicFeeGen += 1
            var feeGen = publicFeeGen
            var namesJustDone = setupDone && setupDone.id === String(s.id)
                ? { label: setupDone.tokenLabel || s.tokenLabel || "token", tx: setupDone.tx || "", account: setupDone.account || "" }
                : null
            confirm = { id: String(s.id), isPrivate: false, isToken: !Logic.isNative(s.token), isAta: resolved.isAta, tokenName: r.token_name || s.tokenLabel || "",
                        setupJustDone: namesJustDone,
                        vestsOverTime: Logic.vestsOverTime(s),
                        allClaimed: Logic.claimTakesTheRest(s),
                        left: Logic.stillInSchedule(s),
                        snapshot: Logic.scheduleSnapshot(s), names: r, amountDisplay: amtDisp,
                        destAccount: dest, to: to, approveAs: to !== "" ? payer : "",
                        feePayer: payer,
                        feeText: "Estimating the fee… " + Logic.publicFeeLine(Logic.labelled(payer, root.names)),
                        fee: { ok: true, message: "", alarm: false } }
            var payerArg = payer ? ("Public/" + Logic.base58Of(payer)) : ""
            call("pre_claim_summary", [Logic.scheduleArg(s), payerArg], function(q) {
                if (feeGen !== root.publicFeeGen || !root.confirm || root.confirm.isPrivate || root.confirm.walletSigner || root.confirm.needsHolding) return
                var payerLabel = Logic.labelled(root.confirm.feePayer || root.confirm.destAccount, root.names)
                if (q && q.ok) root.seenFees = Logic.rememberFee(root.seenFees, root.info ? root.info.network : null, "claim", "", Logic.claimFeeSeen(s, q.summary))
                var parsed = Logic.namesPublicFee(q && q.ok ? q.summary : null, payerLabel, root.nativeDecimals, root.confirm.left)
                root.confirm = Object.assign({}, root.confirm, {
                    feeText: parsed.fee,
                    fee: { ok: true, message: parsed.status, alarm: parsed.alarm }
                })
            }, 20000)
        }
        if (to !== "") call("claim_call_to", [Logic.scheduleArg(s), to], built, 120000)
        else call("claim_call", [Logic.scheduleArg(s)], built, 120000)
    }

    /// Build a private claim call and ask Names Wallet to simulate it first (without opening
    /// Names yet) so Vest can show the exact fee, gas check and privacy disclosure here.
    function beginPrivateClaim(privateAccount) {
        var s = selected
        if (!s) return
        resultAt = "claim"
        resultFor = String(s.id)
        lastDetail = ""
        if (Logic.isActionBlockedByDetached(root.detachedWalletSends.concat(root.detachedNamesActions), "claim_private", s.id, s.address_base58 || s.address)) {
            say(Logic.DETACHED_ACTION_BLOCKED_LINE, true)
            return
        }
        say("")
        if (isWalletSigner()) { beginWalletPrivateClaim(s, privateAccount); return }
        busy = true
        workingOn = "summary"
        claimCheckStartedAt = Date.now()
        claimCheckLabel = "Checking the fee on the network…"
        privateClaimGen += 1
        var gen = privateClaimGen
        var snap = Logic.scheduleSnapshot(s)
        readChain()
        call("private_claim_call", [Logic.scheduleArg(s), privateAccount], function(r) {
            busy = false
            workingOn = ""
            claimCheckStartedAt = 0
            claimCheckLabel = ""
            if (gen !== root.privateClaimGen) return
            // Vt1 item 3: dropped before anything is asked of Names Wallet when the selection moved.
            if (!Logic.sameSelection(s, root.selected, root.receiving)) return
            if (!r.ok) { resultAt = "claim"; resultFor = String(s.id); say(r.error, true); return }
            if (Logic.shouldClearClaimCheckStatus(resultLine, resultBad)) say("")
            var otherProgram = Logic.callProgramProblem(r, s)
            if (otherProgram !== "") { resultAt = "claim"; resultFor = String(s.id); say(otherProgram, true); return }
            var isToken = r.is_token === true
            var privAmtDisp = Logic.trimModuleDisplayAmount(r.amount_display, s.decimals)
            confirm = {
                id: String(s.id),
                isPrivate: true,
                isToken: isToken,
                left: Logic.stillInSchedule(s),
                vestsOverTime: Logic.vestsOverTime(s),
                amount: r.amount || "",
                amountDisplay: privAmtDisp,
                destAccount: r.account,
                signer: r.caller,
                signerHex: r.caller_hex,
                disclosure: r.disclosure || "",
                checkingFee: true,
                checkStartedAt: Date.now(),
                needsProver: false,
                quoteChecked: false,
                checkResult: null,
                feeText: "Working out the fee…",
                fee: { ok: false, message: "Names Wallet is working out the fee…" }
            }
            wallet.proposePrivateCall(r.account, r.call, r.summary, privateClaimHandlers(gen, String(s.id), privAmtDisp, isToken, snap), { open: false })
        }, 120000)
    }

    function openPrivateClaim() {
        if (!confirm || !confirm.isPrivate || confirm.checkingFee || !confirm.fee.ok) return
        if (confirm.walletSigner) { confirmWalletPrivateClaim(); return }
        wallet.open()
    }

    /// The holding set-up a public token claim needs first (Names Wallet 0.21): one approval in
    /// Names Wallet; once it has landed, the claim is checked again and offered.
    function setupHolding() {
        if (!confirm || !confirm.needsHolding || confirm.checkingFee || (confirm.needsAtaSetup && !confirm.fee.ok)) return
        var c = confirm
        if (c.walletSigner && c.needsAtaSetup) { confirmWalletAtaSetup(c); return }
        if (!c.setup) return
        var sid = String(c.id || "")
        resultAt = "claim"
        resultFor = sid
        lastDetail = ""
        busy = true
        workingOn = "setup"
        setupDone = null
        var token = Logic.setupTokenName(c.names)
        var prefer = c.needsAtaSetup ? c.names.caller : c.names.to
        var setupMeta = { id: sid, tokenName: token, needsAtaSetup: !!c.needsAtaSetup, ataAccount: c.ataAccount || "", tokenBase58: c.tokenBase58 || "", destAccount: c.destAccount || "", to: c.to || "", feePayer: c.feePayer || "" }
        wallet.proposeCall(c.setup.program, c.setup.accounts_json, c.setup.instruction_hex, c.setup.summary, {
            sent: function(v, watch) { v.scheduleId = sid; v.isSetup = true; root.claimWatch = watch; root.claimRequest = v; savePendingNamesRequest("setup", v, setupMeta) },
            update: function(v) { v.scheduleId = sid; v.isSetup = true; root.claimRequest = v; savePendingNamesRequest("setup", v, setupMeta) },
            done: function(v) {
                root.busy = false
                root.workingOn = ""
                root.claimRequest = null
                root.claimWatch = null
                root.resultAt = "claim"
                root.resultFor = sid
                var tx = Logic.requestTx(v)
                var setupSched = findById(schedules, sid)
                var setupAddr = setupSched ? (setupSched.address_base58 || setupSched.address || "") : ""
                var finishSetupHolding = function() {
                    root.confirm = null
                    root.resultAt = "claim"
                    root.resultFor = sid
                    // Vest 0.10.3+: said before the claim card that follows.
                    root.setupDone = { id: sid, tokenLabel: token, tx: tx, account: c.ataAccount || "", line: Logic.setupDoneLine(c.needsAtaSetup && c.ataAccount ? Logic.short(c.ataAccount) : Logic.labelled(c.destAccount, root.names), token) }
                    root.say((c.needsAtaSetup ? "Your fixed " + token + " account" : (c.to ? "The " + token + " holding on " + Logic.labelled(c.destAccount, root.names) : "Your " + token + " holding")) + " is set up" + (tx ? " · transaction " + Logic.short(tx) : "") + ". Checking the claim…", false, "", false, tx, true)
                    root.invalidateReceiverDest(true)
                    root.readTokenHoldings()
                    if (root.selected && String(root.selected.id) === sid) root.beginClaim()
                }
                if ((v.state === "done" || Logic.isSentWaiting(v)) && tx !== "") {
                    root.confirm = null
                    var setupWaitNext = "Once it is final (6 blocks), Vest checks the claim automatically."
                    root.say(Logic.sentWaitingLine({ tx: tx }), false, setupWaitNext, false, tx, true)
                    root.startPendingPoll({ kind: "setup", scheduleId: sid, scheduleAddress: setupAddr, at: "claim", tx: tx, nextWaiting: setupWaitNext, tokenName: token, needsAtaSetup: !!c.needsAtaSetup, ataAccount: c.ataAccount || "", destAccount: c.destAccount || "", to: c.to || "", onFinal: finishSetupHolding })
                } else if (v.state === "done") {
                    clearPendingNamesRequest()
                    finishSetupHolding()
                } else if (Logic.isSentWaiting(v)) {
                    clearPendingNamesRequest()
                    root.confirm = null
                    root.say(Logic.sentWaitingLine(v), false, "Once it has landed, press Check claim again: the claim follows.", false, tx, true)
                } else {
                    clearPendingNamesRequest()
                    var setupBad = Logic.isSendFailure(v)
                    if (c.needsAtaSetup && setupBad && root.confirm && String(root.confirm.id) === sid) {
                        root.confirm = Object.assign({}, root.confirm, { ataFallback: Logic.namesAtaFallbackLine(token, c.tokenBase58) })
                    }
                    root.say(Logic.sendFailedLine(v, "the " + token + " account set-up"), setupBad, "", Logic.sendFailedInNames(v) || Logic.isFeeReserveFailure(v), "", setupBad)
                }
            },
            failed: function(e) {
                clearPendingNamesRequest()
                root.claimRequest = null
                root.claimWatch = null
                root.busy = false
                root.workingOn = ""
                root.resultAt = "claim"
                root.resultFor = sid
                var m = Logic.namesCallError(e.error)
                root.lastDetail = m.detail
                if (c.needsAtaSetup && root.confirm && String(root.confirm.id) === sid) {
                    root.confirm = Object.assign({}, root.confirm, { ataFallback: Logic.namesAtaFallbackLine(token, c.tokenBase58) })
                } else {
                    root.say(m.line, true)
                }
            }
        }, Logic.callOptions(prefer))
    }

    function confirmClaim() {
        if (!confirm || confirm.checkingFee || !confirm.fee.ok) return
        var c = confirm
        if (c.walletSigner) { confirmWalletPublicClaim(c); return }
        var sid = String(c.id || "")
        var snap = c.snapshot || Logic.scheduleSnapshot(findById(schedules, sid))
        resultAt = "claim"
        resultFor = sid
        busy = true
        workingOn = "claim"
        var claimMeta = {
            id: sid,
            amount: c.amount || "",
            amountDisplay: c.amountDisplay || "",
            destAccount: c.destAccount || "",
            feePayer: c.feePayer || "",
            isToken: !!c.isToken,
            isAta: !!c.isAta,
            tokenName: c.tokenName || "",
            to: c.to || "",
            allClaimed: !!c.allClaimed,
            snapshot: snap
        }
        var shown = function(v) { v.amountDisplay = c.amountDisplay; v.scheduleId = sid; root.claimRequest = v; savePendingNamesRequest("claim", v, claimMeta) }
        // Vest 0.10.5: the beneficiary signs (the "fee paid from" account); Names Wallet 0.22 ticks it.
        wallet.proposeCall(c.names.program, c.names.accounts_json, c.names.instruction_hex, c.names.summary, {
            sent: function(v, watch) { root.claimWatch = watch; shown(v) },
            update: shown,
            done: function(v) {
                v.amountDisplay = c.amountDisplay
                root.busy = false
                root.workingOn = ""
                root.claimRequest = null
                root.claimWatch = null
                root.confirm = null
                root.resultAt = "claim"
                root.resultFor = sid
                var tx = Logic.requestTx(v)
                var claimSched = findById(schedules, sid)
                var claimAddr = claimSched ? (claimSched.address_base58 || claimSched.address || "") : ""
                var finishPublicClaim = function() {
                    root.failedAction = null
                    root.setupDone = null
                    root.resultAt = "claim"
                    root.resultFor = sid
                    root.applyImmediateClaimUpdate(sid, { amount: c.amount || "", claimed_total: "" })
                    root.say("Claimed " + (v.amountDisplay || "") + (tx ? " · transaction " + Logic.short(tx) : "") + ".", false, Logic.nextLine("claim", { toLabel: Logic.claimResultToLabel(c, root.names), native: c.isToken === false, allClaimed: !!c.allClaimed }), false, tx, true)
                    root.refresh()
                }
                if ((v.state === "done" || Logic.isSentWaiting(v)) && tx !== "") {
                    var claimWaitNext = "Vest keeps checking until the transaction is final (6 blocks)."
                    root.say(Logic.sentWaitingLine({ tx: tx }), false, claimWaitNext, false, tx, true)
                    root.startPendingPoll({ kind: "claim", isPrivate: false, scheduleId: sid, scheduleAddress: claimAddr, snapshot: snap, at: "claim", tx: tx, nextWaiting: claimWaitNext, amount: c.amount || "", amountDisplay: c.amountDisplay || "", destAccount: c.destAccount || "", feePayer: c.feePayer || "", isToken: !!c.isToken, isAta: !!c.isAta, tokenName: c.tokenName || "", to: c.to || "", allClaimed: !!c.allClaimed, onFinal: finishPublicClaim })
                } else if (v.state === "done") {
                    clearPendingNamesRequest()
                    finishPublicClaim()
                } else if (Logic.isSentWaiting(v)) {
                    clearPendingNamesRequest()
                    root.say(Logic.sentWaitingLine(v), false, "Vest refreshes until the schedule shows the claim.", false, tx, true)
                    root.startPendingPoll({ kind: "claim", isPrivate: false, scheduleId: sid, scheduleAddress: claimAddr, snapshot: snap, at: "claim", tx: tx })
                    root.refresh()
                } else {
                    clearPendingNamesRequest()
                    var claimRes = Logic.namesRequestResult(v, "the claim")
                    root.failedAction = claimRes.bad ? { kind: "claim", scheduleId: sid, snapshot: snap } : null
                    root.say(claimRes.line, claimRes.bad, "", claimRes.openNames, "", claimRes.keep, claimRes.muted)
                    Qt.callLater(root.scrollResultIntoView)
                    root.refresh(true)
                }
            },
            failed: function(r) {
                clearPendingNamesRequest()
                root.claimRequest = null
                root.claimWatch = null
                busy = false
                workingOn = ""
                resultAt = "claim"
                resultFor = sid
                failedAction = { kind: "claim", scheduleId: sid, snapshot: snap }
                var m = Logic.namesCallError(r.error)
                lastDetail = m.detail
                say(m.line, true, "", false, "", true)
            }
        }, Logic.callOptions(c.names.caller))
    }

    function cancelClaim() {
        if (walletPrivateJob !== null || (walletSendJob !== null && walletSendJob.kind === "claim")) return
        pendingAtaRecheckTimer.stop()
        publicFeeGen += 1
        var hadRequest = false
        var scheduleId = confirm ? String(confirm.id || "") : (selected ? String(selected.id) : "")
        var setupTx = (confirm && confirm.setupJustDone && confirm.setupJustDone.tx)
            || (setupDone && setupDone.id === scheduleId && setupDone.tx)
            || ""
        var setupSent = !!(setupTx
            || (confirm && confirm.setupJustDone)
            || (setupDone && setupDone.id === scheduleId))
        var setupLabel = (confirm && confirm.setupJustDone && confirm.setupJustDone.label)
            || (setupDone && setupDone.id === scheduleId && setupDone.tokenLabel)
            || (confirm && confirm.tokenName)
            || (selected && selected.tokenLabel)
            || "token"
        if (confirm && confirm.isPrivate) {
            privateClaimGen += 1
            if (claimWatch) { claimWatch.stop(); claimWatch = null }
            if (claimRequest && claimRequest.request) {
                hadRequest = true
                wallet.withdraw(claimRequest.request, function() {}, function() {})
            }
            clearPendingPrivateClaim()
            claimRequest = null
            busy = false
            workingOn = ""
        }
        confirm = null
        setupDone = null
        resultAt = "claim"
        resultFor = scheduleId
        var msg = Logic.cancelClaimResultLine({
            setupSent: setupSent,
            tokenLabel: setupLabel,
            setupTx: setupTx,
            hadRequest: hadRequest
        })
        if (setupSent) say(msg, false, "", false, setupTx, true)
        else say(msg)
    }

    function withdrawClaim() {
        var scheduleId = confirm ? String(confirm.id || "") : (selected ? String(selected.id) : "")
        if (claimRequest) wallet.withdraw(claimRequest.request, function() {}, function(r) {
            if (Logic.isUnknownNamesRequestError(r && r.error)) {
                clearPendingNamesRequest()
                if (claimWatch) { claimWatch.stop(); claimWatch = null }
                claimRequest = null
                confirm = null
                busy = false
                workingOn = ""
                readChain(true)
                return
            }
            resultAt = "claim"
            resultFor = scheduleId
            say(r.error, true)
        })
    }

    function askWalletTransfer(id, typed) {
        var s = selected
        var targetLabel = transferTo && transferTo.ok ? transferTo.text : typed.account
        walletTransferSheet = {
            id: String(id),
            schedule: s,
            target: typed.account,
            typedText: transferField.text,
            sheet: Logic.walletActionSheet("transfer", { schedule: s, target: typed.account, targetLabel: targetLabel }, root.names)
        }
    }

    function confirmWalletTransfer() {
        if (!walletTransferSheet) return
        var w = walletTransferSheet
        walletTransferSheet = null
        var sentTransferText = w.typedText !== undefined ? w.typedText : w.target
        startWalletSend("transfer", { id: w.id, new_beneficiary: w.target }, {
            workingOn: "transfer",
            resultAt: "transfer",
            resultFor: w.id,
            scheduleId: w.id,
            sentValues: { transferText: sentTransferText },
            fallbackError: "Couldn't transfer schedule.",
            onDone: function(r, sent) {
                var tx = r.tx && r.tx.hash ? String(r.tx.hash) : ""
                var transferRef = Logic.scheduleRef(w.schedule, w.schedule ? (w.schedule.address_base58 || w.schedule.address) : "")
                var sentText = sent && sent.transferText !== undefined ? sent.transferText : sentTransferText
                if (transferField.text.trim() === String(sentText || "").trim()) transferField.text = ""
                say((transferRef ? "Schedule " + transferRef : "This schedule") + " now goes to " + w.target + Logic.txFeeSuffix(r, root.nativeDecimals) + (tx ? " · transaction " + Logic.short(tx) : "") + ".", false, Logic.nextLine("transfer"), false, tx, true)
            }
        })
    }

    function doTransfer(id, target) {
        resultAt = "transfer"
        resultFor = String(id)
        lastDetail = ""
        if (isDetachedBlocked("transfer", id, selected)) { say(Logic.DETACHED_ACTION_BLOCKED_LINE, true); return }
        var typed = Logic.accountInput(target)
        if (!typed.ok) { say("Enter the address or LNS name of the person receiving.", true); return }
        if (Logic.problemRole(typed.account) !== "") { say(Logic.problemRole(typed.account), true); return }
        if (isWalletSigner()) { askWalletTransfer(id, typed); return }
        namesWrite("transfer", "transfer_call", [String(id), typed.account], function(built, v) {
            var tx = Logic.requestTx(v)
            var transferRef = Logic.scheduleRef(selected, built.schedule_address || (selected ? selected.address_base58 || selected.address : ""))
            transferField.text = ""
            say((transferRef ? "Schedule " + transferRef : "This schedule") + " now goes to " + typed.account + (tx ? " · transaction " + Logic.short(tx) : "") + ".", false, Logic.nextLine("transfer"), false, tx, true)
        }, null, selected)
    }

    // ── Paying out ──────────────────────────────────────────────────────────────────

    function clearCreateError() {
        if (resultAt === "create" && resultBad) say("")
    }

    function removeTranche(i) {
        var idx = i
        if (idx < 0 || idx >= cTranches.length || cTranches.length <= 1) return
        cTranches.splice(idx, 1)
        trancheEdits += 1
        clearCreateError()
        trancheCount = cTranches.length
    }

    function amountOf(text) {
        return Logic.toBase(text, root.isTokenCreate ? root.activeTokenDecimals : root.nativeDecimals)
    }

    function sharedParams() {
        return {
            kind: cKind,
            token: root.isTokenCreate ? root.activeTokenDef : "LEZ",
            start: startField.ms, cliff: cliffField.ms, end: endField.ms,
            cancelable: cCancelable, transferable: cTransferable,
            cancelAuthority: cCancelable ? cancelAuthField.text.trim() : "",
            milestoneAuthority: cKind === "milestone" ? milestoneAuthField.text.trim() : "",
            sponsorDeposit: root.isTokenCreate && root.cSponsorOn ? Logic.toBase(sponsorDepositField.text, root.nativeDecimals) : "",
            sponsorPerClaim: root.isTokenCreate && root.cSponsorOn ? Logic.toBase(sponsorPerClaimField.text, root.nativeDecimals) : ""
        }
    }

    /// A change signed through Names Wallet: the module builds the call (`<method>` → {program,
    /// accounts_json, instruction_hex, summary, caller}), Names shows it and the person approves,
    /// choosing `caller`. `done(built, status)` runs once Names says it was sent.
    function namesWrite(what, method, args, done, summaryFor, targetSchedule) {
        var targetAt = root.resultAt
        var targetFor = root.resultFor
        var actionKind = String(what || "").split(":")[0]
        var snap = Logic.scheduleSnapshot(targetSchedule)
        say("")
        // A token schedule's cancel or change goes through Names Wallet 0.21 or later.
        var tokenProblem = targetSchedule ? Logic.tokenWriteProblem(wallet.features, !Logic.isNative(targetSchedule.token), "manage") : ""
        if (tokenProblem !== "") { say(tokenProblem, true); return }
        busy = true
        workingOn = what
        call(method, args, function(r) {
            if (!r.ok) { busy = false; workingOn = ""; root.resultAt = targetAt; root.resultFor = targetFor; say(r.error, true); return }
            // Built for the Vest program the schedule lives in (an earlier deployment's own), or not sent.
            var otherProgram = Logic.callProgramProblem(r, targetSchedule)
            if (otherProgram !== "") { busy = false; workingOn = ""; root.resultAt = targetAt; root.resultFor = targetFor; say(otherProgram, true); return }
            var thing = Logic.writeWhat(what)
            // The summary Names shows is Vest's own words: say the LNS name the person typed, not only an address.
            var summary = summaryFor ? summaryFor(r) : r.summary
            // Vest 0.10.5: the account the module chose to sign (creator, cancel or milestone
            // authority, beneficiary) is ticked on Names Wallet 0.22's sheet.
            var lastProgressKey = "pending:"
            var writeMeta = { actionKind: actionKind, what: thing, targetAt: targetAt, targetFor: targetFor, scheduleAddress: r.schedule_address || "", snapshot: snap }
            wallet.proposeCall(r.program, r.accounts_json, r.instruction_hex, summary, {
                sent: function(v, watch) {
                    var st = (v && v.state) || "pending"
                    var tx = Logic.requestTx(v)
                    lastProgressKey = "pending:"
                    root.writeWatch = watch
                    root.writeRequest = { request: v.request, state: st, tx: tx, built: r, done: done, what: thing }
                    savePendingNamesRequest("write", v, writeMeta)
                    root.resultAt = targetAt
                    root.resultFor = targetFor
                    root.say("In Names Wallet, choose " + Logic.labelled(r.caller_hex || r.caller, root.names) + " and approve. You come back here after.")
                },
                update: function(v) {
                    var st = (v && v.state) || ""
                    var tx = Logic.requestTx(v)
                    var key = st + ":" + tx
                    root.writeRequest = { request: (v && v.request) || (root.writeRequest ? root.writeRequest.request : ""), state: st, tx: tx, built: r, done: done, what: thing }
                    savePendingNamesRequest("write", v, writeMeta)
                    if (key === lastProgressKey) return
                    var progress = Logic.writeProgress(v, thing)
                    if (!progress) return
                    lastProgressKey = key
                    root.resultAt = targetAt
                    root.resultFor = targetFor
                    root.say(progress.line, false, progress.next, false, tx, Logic.isSentWaiting(v))
                },
                done: function(v) {
                    root.writeWatch = null
                    root.writeRequest = null
                    root.busy = false
                    root.workingOn = ""
                    root.resultAt = targetAt
                    root.resultFor = targetFor
                    var tx = Logic.requestTx(v)
                    var finishWrite = function() {
                        root.resultAt = targetAt
                        root.resultFor = targetFor
                        root.failedAction = null
                        done(r, v)
                        root.readTokenHoldings()
                        root.refresh()
                    }
                    if ((v.state === "done" || Logic.isSentWaiting(v)) && tx !== "") {
                        var writeWaitNext = "Vest keeps checking until the transaction is final (6 blocks)."
                        root.say(Logic.sentWaitingLine({ tx: tx }), false, writeWaitNext, false, tx, true)
                        root.startPendingPoll({ kind: actionKind, actionKind: actionKind, scheduleId: targetFor, snapshot: snap, scheduleAddress: r.schedule_address || "", at: targetAt, tx: tx, nextWaiting: writeWaitNext, onFinal: finishWrite })
                    } else if (v.state === "done") {
                        clearPendingNamesRequest()
                        finishWrite()
                    } else if (Logic.isSentWaiting(v)) {
                        clearPendingNamesRequest()
                        root.say(Logic.sentWaitingLine(v), false, "Vest refreshes until the schedule shows the change.", false, tx, true)
                        root.startPendingPoll({ kind: actionKind, actionKind: actionKind, scheduleId: targetFor, snapshot: snap, scheduleAddress: r.schedule_address || "", at: targetAt, tx: tx })
                        root.readTokenHoldings()
                        root.refresh()
                    } else {
                        clearPendingNamesRequest()
                        var writeRes = Logic.namesRequestResult(v, thing)
                        root.failedAction = writeRes.bad ? { kind: actionKind, scheduleId: targetFor, snapshot: snap, scheduleAddress: r.schedule_address || "" } : null
                        root.say(writeRes.line, writeRes.bad, "", writeRes.openNames, "", writeRes.keep, writeRes.muted)
                        Qt.callLater(root.scrollResultIntoView)
                        root.readTokenHoldings()
                        root.refresh(true)
                    }
                },
                failed: function(e) {
                    clearPendingNamesRequest()
                    root.writeWatch = null
                    root.writeRequest = null
                    root.busy = false
                    root.workingOn = ""
                    root.resultAt = targetAt
                    root.resultFor = targetFor
                    root.failedAction = { kind: actionKind, scheduleId: targetFor, snapshot: snap, scheduleAddress: r.schedule_address || "" }
                    var m = Logic.namesCallError(e.error)
                    root.lastDetail = m.detail
                    root.say(m.line, true, "", false, "", true)
                }
            }, Logic.callOptions(r.caller))
        }, 120000)
    }

    /// Look up what was typed in the payout box (an LNS name or an address) and say who it is.
    /// A name goes to Names Wallet's own lookup when it is connected (the schedule is then made
    /// for the account Names found); otherwise, and for an address, to the vesting module.
    function checkPayee(when) {
        var t = beneficiaryField.text.trim()
        if (t === "") { payee = null; return }
        // Vest 0.10.4: only a complete address after a pause, a whole name only on Enter or
        // leaving the box; never a part of what is being typed (Logic.payeeLookupNow).
        if (!Logic.payeeLookupNow(t, when)) return
        // Already found or being looked up for exactly this text: not asked again.
        if (payee !== null && payee.typed === t && (payee.checking || payee.ok)) return
        payee = { ok: false, checking: true, typed: t, text: "Checking " + t + "…" }
        // Ask Names Wallet and Vest's own lookup (it reads the chain directly) at once; the first
        // account found wins, so a busy Names Wallet (catching up with the chain) never leaves this
        // spinning, and a failure of one waits for the other (Logic.payeePick).
        var answered = false
        var askNames = namesState === "connected" && Logic.accountKind(t) === "name"
        var out = askNames ? 2 : 1
        var earlier = null
        var settle = function(v) {
            out -= 1
            if (answered || beneficiaryField.text.trim() !== t) return
            var pick = Logic.payeePick(v, out > 0, earlier)
            if (pick === null) { earlier = v; return }
            answered = true
            payee = Object.assign({ typed: t }, pick)
        }
        if (askNames)
            wallet.resolve(t, function(r) { settle(Logic.payeeFromNames(t, r)) })
        call("resolve_name", [t], function(r) { settle(Logic.payeeLine(t, r, root.activeSigner)) }, 30000)
    }

    Timer { id: payeeTimer; interval: Logic.PAYEE_PAUSE_MS; onTriggered: root.checkPayee("typing") }

    // The transfer box shows who a name points to before the (irreversible) move. As the payout
    // box: a whole name only on Enter or leaving the box, never a part of what is being typed.
    function checkTransferTo(when) {
        var t = transferField.text.trim()
        if (t === "") { transferTo = null; return }
        if (!Logic.payeeLookupNow(t, when)) return
        if (transferTo !== null && transferTo.typed === t && (transferTo.checking || transferTo.ok)) return
        transferTo = { ok: false, checking: true, typed: t, text: "Checking " + t + "…" }
        call("resolve_name", [t], function(r) { if (transferField.text.trim() === t) transferTo = Object.assign({ typed: t }, Logic.transferToLine(t, r, root.activeSigner)) }, 30000)
    }

    Timer { id: transferTimer; interval: Logic.PAYEE_PAUSE_MS; onTriggered: root.checkTransferTo("typing") }

    function doCreate() {
        receipt = null
        resultAt = "create"
        resultFor = ""
        lastDetail = ""
        if (Logic.isActionBlockedByDetached(root.detachedWalletSends.concat(root.detachedNamesActions), "create", "", "")) {
            say(Logic.DETACHED_ACTION_BLOCKED_LINE, true)
            return
        }
        var isTok = root.isTokenCreate
        if (!isTok && cCreator === "") { say("Choose which of your accounts pays.", true); return }
        if (Logic.payeeBlocksCreate(root.payee, root.activeSigner)) { say(root.payee.text, true); return }
        var p = sharedParams()
        var tokUnit = root.activeTokenUnit
        if (!isWalletSigner()) {
            var tokenProblem = Logic.tokenWriteProblem(wallet.features, isTok, "create")
            if (tokenProblem !== "") { say(tokenProblem, true); return }
        }
        var typedProblem = cAssetMode === "custom" ? Logic.tokenCheckProblem(customTokenCheck, customTokenField.text) : ""
        if (typedProblem !== "") { say(typedProblem, true); return }
        if (isTok) {
            var tokErr = Logic.tokenAddressProblem(p.token)
            if (tokErr !== "") { say(tokErr, true); return }
            // Vest 0.10.3: the token's decimals must be known before an amount is read.
            if (root.activeToken === null) { say(Logic.TOKEN_NOT_CHECKED, true); return }
        }
        p.beneficiary = beneficiaryField.text.trim()
        // A name Names Wallet looked up: the schedule is for the account it found.
        var found = Logic.payeeAccount(root.payee, p.beneficiary)
        if (found !== "") p.beneficiary = found
        var benProblem = Logic.problemRole(p.beneficiary)
        if (benProblem !== "") { say("Who receives it: " + benProblem, true); return }
        if (cKind !== "milestone") {
            var amtProblem = isTok
                ? Logic.tokenAmountProblem(amountField.text, "Amount", tokUnit, root.activeTokenDecimals)
                : Logic.amountProblem(amountField.text, "Amount", root.nativeDecimals)
            if (amtProblem !== "") { say(amtProblem, true); return }
        } else {
            for (var i = 0; i < cTranches.length; i++) {
                var trProblem = isTok
                    ? Logic.tokenAmountProblem(cTranches[i], "Milestone " + (i + 1), tokUnit, root.activeTokenDecimals)
                    : Logic.amountProblem(cTranches[i], "Milestone " + (i + 1), root.nativeDecimals)
                if (trProblem !== "") { say(trProblem, true); return }
            }
        }
        if (isTok && root.cSponsorOn) {
            var spProblem = Logic.sponsorProblem(sponsorDepositField.text, sponsorPerClaimField.text, root.nativeDecimals)
            if (spProblem !== "") { say(spProblem, true); return }
        }
        p.amount = amountOf(amountField.text)
        p.tranches = cKind === "milestone" ? cTranches.map(amountOf) : []
        var v = Logic.validateCreate(p, root.viewTime())
        if (!v.ok) { say(v.errors[0], true); return }
        // Paying out a token: the paying account IS that token's account (no account picker).
        // Check token balance and that account's LEZ for create fees (+ optional sponsor float).
        var payer = isTok ? root.tokenPayerAccount : findById(publicAccounts, cCreator)
        var tokenFeeCheck = null
        if (!isTok) {
            var notEnough = Logic.shortOfFunds(payer ? payer.balance : null, p.amount, p.tranches, root.nativeDecimals)
            if (notEnough !== "") { say(notEnough, true); return }
        } else {
            var choice = root.selectedPayToken || (root.selectedHolding ? Object.assign({ hasHolding: true }, root.selectedHolding) : {
                definition: p.token,
                name: root.activeToken ? root.activeToken.name : "",
                symbol: root.activeToken ? root.activeToken.symbol : "",
                decimals: root.activeTokenDecimals,
                balance: "0",
                hasHolding: false
            })
            var tokStatus = Logic.tokenPayerStatus(
                choice,
                root.activeSigner,
                p.amount,
                p.tranches,
                payer,
                root.cSponsorOn ? p.sponsorDeposit : "0",
                root.nativeDecimals,
                root.tokenHoldingsLoaded
            )
            tokenFeeCheck = tokStatus.feeCheck || Logic.tokenCreateFeeCheck(payer, root.cSponsorOn ? p.sponsorDeposit : "0", root.nativeDecimals, root.activeSigner)
            if (!tokStatus.ok) { say(tokStatus.line, true); return }
            if (!payer && (root.isWalletSigner() || root.tokenHoldingsLoaded)) {
                say("No ordinary account in this wallet holds this token yet. Move tokens to an ordinary public account first, then create.", true)
                return
            }
        }
        var looked = found !== "" ? root.payee.resolved : []
        var typed = beneficiaryField.text.trim()
        // What was sent, kept for the receipt: the form may change while Names Wallet asks.
        var creatorId = payer ? payer.id : cCreator
        var sentPayee = root.payee
        var rowObj = Logic.toCreateRow(p, creatorId)
        if (isWalletSigner()) {
            var totalBase = cKind === "milestone" ? Logic.sumAmounts(p.tranches) : p.amount
            var amtDisp = isTok
                ? Logic.tokenAmountText(totalBase, tokUnit, root.activeTokenDecimals)
                : Logic.lezText(totalBase, root.nativeDecimals)
            var toLabel = Logic.accountKind(typed) === "name" ? typed : Logic.labelled(p.beneficiary, root.names)
            var spLine = isTok && root.cSponsorOn
                ? "Includes " + Logic.lezText(p.sponsorDeposit, root.nativeDecimals) + " fee float (" + Logic.lezText(p.sponsorPerClaim, root.nativeDecimals) + " per claim)."
                : ""
            walletCreateSheet = {
                row: rowObj,
                p: p,
                creatorId: creatorId,
                typed: typed,
                payer: payer,
                sentPayee: sentPayee,
                looked: looked,
                amountDisplay: amtDisp,
                sentValues: {
                    beneficiary: beneficiaryField.text,
                    amount: amountField.text,
                    startMs: startField.ms,
                    cliffMs: cliffField.ms,
                    endMs: endField.ms,
                    tranches: cTranches.slice()
                },
                sheet: Logic.walletActionSheet("create", {
                    kind: p.kind,
                    amountDisplay: amtDisp,
                    toLabel: toLabel,
                    creator: creatorId,
                    sponsorLine: spLine,
                    feeLine: isTok && tokenFeeCheck ? tokenFeeCheck.line : Logic.createFeeNote("wallet", root.lezFees, root.nativeDecimals),
                    feeOk: isTok && tokenFeeCheck ? tokenFeeCheck.ok : true
                }, root.names)
            }
            return
        }
        namesWrite("create", "create_call", [JSON.stringify(rowObj)], function(built, v) {
            justCreated = true
            beneficiaryField.text = ""
            payee = null
            amountField.text = ""
            startField.ms = -1
            cliffField.ms = -1
            endField.ms = -1
            startField.close()
            cliffField.close()
            endField.close()
            cTranches = [""]
            trancheCount = 0
            trancheCount = 1
            trancheEdits += 1
            var tx = Logic.requestTx(v)
            call("import_schedule", [built.schedule_address], function(imp) {
                if (imp.ok) applyImportedSchedule(imp)
                var id = imp.ok && imp.chain_id !== undefined && imp.chain_id !== null ? imp.chain_id : ""
                var payerAcct = payer
                    var shown = function(nm) {
                        var toAddr = Logic.receiptTo(sentPayee, p.beneficiary, typed, built.resolved)
                        root.shownAddr = ({})
                        root.receipt = {
                            id: id, amountDisplay: built.amount_display, kind: p.kind, start: p.start, cliff: p.cliff, end: p.end,
                            cancelable: p.cancelable, transferable: p.transferable,
                            tokenAddr: built.token_base58 || "", tokenName: built.token_name || "",
                            sponsorDepositDisplay: built.sponsor_deposit_display || "",
                            sponsorPerClaimDisplay: built.sponsor_per_claim_display || "",
                            fromAddr: payerAcct ? payerAcct.base58 : "", fromName: nm,
                            toAddr: toAddr, toName: Logic.accountKind(typed) === "name" ? typed : (sentPayee && sentPayee.name ? sentPayee.name : ""),
                            tx: tx, code: built.schedule_address || ""
                        }
                        resultAt = "create"
                        resultFor = ""
                        var createdCode = Logic.scheduleCodeShort(built.schedule_address)
                        var createdLabel = id !== ""
                            ? "schedule " + id + (createdCode ? " · " + createdCode : "")
                            : (createdCode ? "schedule " + createdCode : "the schedule")
                        say(Logic.resolvedLines(looked.concat(built.resolved || [])).concat(["Created " + createdLabel + " · " + built.amount_display + (tx ? " · transaction " + Logic.short(tx) : "") + "."]).join(" "),
                            false, Logic.nextLine("create", { id: id, code: built.schedule_address || "", name: nm }), false, tx, true)
                    }
                    if (payerAcct && payerAcct.base58) wallet.reverse(payerAcct.base58, function(rv) { shown(rv && rv.ok && rv.name ? rv.name : "") })
                    else shown("")
                refresh()
            }, 60000)
        }, function(built) { return Logic.createSummary(built, typed) })
    }

    function confirmWalletCreate() {
        if (!walletCreateSheet) return
        var wc = walletCreateSheet
        walletCreateSheet = null
        startWalletSend("create", wc.row, {
            workingOn: "create",
            resultAt: "create",
            resultFor: "",
            scheduleId: "",
            sentValues: wc.sentValues || null,
            fallbackError: "Couldn't create schedule.",
            onDone: function(r, sent) {
                justCreated = true
                if (Logic.isNative(wc.p.token) && r.tx) seenFees = Logic.rememberFee(seenFees, info ? info.network : null, "create", wc.p.kind, r.tx.fee_charged)
                var sv = sent || wc.sentValues || {}
                if (beneficiaryField.text.trim() === String(sv.beneficiary || "").trim()) {
                    beneficiaryField.text = ""
                    payee = null
                }
                if (amountField.text === String(sv.amount || "")) amountField.text = ""
                if (startField.ms === sv.startMs) { startField.ms = -1; startField.close() }
                if (cliffField.ms === sv.cliffMs) { cliffField.ms = -1; cliffField.close() }
                if (endField.ms === sv.endMs) { endField.ms = -1; endField.close() }
                if (Logic.sameTranches(cTranches, sv.tranches)) {
                    cTranches = [""]
                    trancheCount = 0
                    trancheCount = 1
                    trancheEdits += 1
                }
                var tx = r.tx && r.tx.hash ? String(r.tx.hash) : ""
                var id = r.chain_id !== undefined && r.chain_id !== null
                    ? r.chain_id
                    : (r.schedule && r.schedule.chain_id !== undefined && r.schedule.chain_id !== null ? r.schedule.chain_id : "")
                var code = r.schedule_address || ""
                var amtDisp = (r.schedule && r.schedule.total_display) || wc.amountDisplay || ""
                var toAddr = Logic.receiptTo(wc.sentPayee, wc.p.beneficiary, wc.typed, r.resolved)
                root.shownAddr = ({})
                root.receipt = {
                    id: id, amountDisplay: amtDisp, kind: wc.p.kind, start: wc.p.start, cliff: wc.p.cliff, end: wc.p.end,
                    cancelable: wc.p.cancelable, transferable: wc.p.transferable,
                    tokenAddr: !Logic.isNative(wc.p.token) ? Logic.base58Of(wc.p.token) : "",
                    tokenName: r.token_name || "",
                    sponsorDepositDisplay: wc.p.sponsorDeposit ? Logic.lezText(wc.p.sponsorDeposit, root.nativeDecimals) : "",
                    sponsorPerClaimDisplay: wc.p.sponsorPerClaim ? Logic.lezText(wc.p.sponsorPerClaim, root.nativeDecimals) : "",
                    fromAddr: wc.payer ? wc.payer.base58 : "", fromName: wc.payer && wc.payer.name ? wc.payer.name : "",
                    toAddr: toAddr, toName: Logic.accountKind(wc.typed) === "name" ? wc.typed : (wc.sentPayee && wc.sentPayee.name ? wc.sentPayee.name : ""),
                    tx: tx, code: code
                }
                var createdCode = Logic.scheduleCodeShort(code)
                var createdLabel = id !== ""
                    ? "schedule " + id + (createdCode ? " · " + createdCode : "")
                    : (createdCode ? "schedule " + createdCode : "the schedule")
                say(Logic.resolvedLines(wc.looked.concat(r.resolved || [])).concat(["Created " + createdLabel + " · " + amtDisp + Logic.txFeeSuffix(r, root.nativeDecimals) + (tx ? " · transaction " + Logic.short(tx) : "") + "."]).join(" "),
                    false, Logic.nextLine("create", { id: id, code: code }), false, tx, true)
            }
        })
    }

    function askGrave(kind, s, extra) {
        sheet = Object.assign({ kind: kind, schedule: s }, extra || {})
        readChain()
    }

    function doGrave() {
        var k = sheet.kind, s = sheet.schedule, idx = sheet.index
        resultAt = "manage"
        resultFor = String(s.id)
        lastDetail = ""
        sheet = null
        var sendKindCheck = k === "cancel" ? "cancel" : (k === "irrevocable" ? "make_irrevocable" : "signal_milestone")
        if (Logic.isActionBlockedByDetached(root.detachedWalletSends.concat(root.detachedNamesActions), sendKindCheck, s.id, s.address_base58 || s.address)
                || Logic.isActionBlockedByDetached(root.detachedNamesActions, k, s.id, s.address_base58 || s.address)) {
            say(Logic.DETACHED_ACTION_BLOCKED_LINE, true)
            return
        }
        // Vt1 item 6 (cancel), vt2 item 6 (permanent): everything unlocked while the sheet was open: nothing to send.
        if ((k === "cancel" || k === "irrevocable") && Logic.nothingToCancel(findById(schedules, s.id) || s, viewTime())) { say(k === "cancel" ? Logic.NOTHING_TO_CANCEL : Logic.NOTHING_TO_MAKE_PERMANENT); return }
        if (isWalletSigner()) {
            var sendKind = sendKindCheck
            var sendArgs = k === "signal"
                ? { id: Logic.scheduleArg(s), index: String(idx) }
                : { id: Logic.scheduleArg(s) }
            startWalletSend(sendKind, sendArgs, {
                workingOn: k === "signal" ? ("signal:" + s.id + ":" + idx) : (k + ":" + s.id),
                resultAt: "manage",
                resultFor: String(s.id),
                scheduleId: String(s.id),
                fallbackError: "Couldn't send this change.",
                onDone: function(r) {
                    var tx = r.tx && r.tx.hash ? String(r.tx.hash) : ""
                    var code = Logic.scheduleCodeShort(s.address_base58 || s.address)
                    var ref = Logic.scheduleRef(s, code)
                    var feePart = Logic.txFeeSuffix(r, root.nativeDecimals)
                    if (k === "cancel") {
                        say(Logic.cancelResultLine(Logic.scheduleNumber(s), code, Logic.trimModuleDisplayAmount(r.refund_display || "", s.decimals), "", false, tx).replace(/\.$/, "") + feePart + ".", false, Logic.nextLine("cancel"), false, tx, true)
                    } else if (k === "irrevocable") {
                        say((ref ? "Schedule " + ref : "This schedule") + " is now permanent" + feePart + (tx ? " · transaction " + Logic.short(tx) : "") + ".", false, Logic.nextLine("irrevocable"), false, tx, true)
                    } else {
                        say("Unlocked milestone " + (Number(idx) + 1) + " of " + (ref ? "schedule " + ref : "this schedule") + ": " + Logic.trimModuleDisplayAmount(r.amount_display || "", s.decimals) + feePart + (tx ? " · transaction " + Logic.short(tx) : "") + ".", false, Logic.nextLine("signal"), false, tx, true)
                    }
                }
            })
            return
        }
        if (k === "cancel")
            namesWrite("cancel:" + s.id, "cancel_call", [Logic.scheduleArg(s)], function(built, v) {
                var tx = Logic.requestTx(v)
                var cancelCode = Logic.scheduleCodeShort(built.schedule_address || s.address_base58 || s.address)
                // What was locked when the call was built; the exact refund follows once a read shows the cancel.
                say(Logic.cancelResultLine(Logic.scheduleNumber(s), cancelCode, "", built.amount_display, Logic.vestsOverTime(s), tx), false, Logic.nextLine("cancel"), false, tx, true)
                cancelLanded = { id: String(s.id), number: Logic.scheduleNumber(s), code: cancelCode, tx: tx, line: resultLine }
            }, null, s)
        else
            namesWrite("irrevocable:" + s.id, "irrevocable_call", [Logic.scheduleArg(s)], function(built, v) {
                var tx = Logic.requestTx(v)
                var permRef = Logic.scheduleRef(s, built.schedule_address || s.address_base58 || s.address)
                say((permRef ? "Schedule " + permRef : "This schedule") + " is now permanent" + (tx ? " · transaction " + Logic.short(tx) : "") + ".", false, Logic.nextLine("irrevocable"), false, tx, true)
            }, null, s)
    }

    function doSignal(s, index) {
        resultAt = "manage"
        resultFor = String(s.id)
        lastDetail = ""
        if (Logic.isActionBlockedByDetached(root.detachedWalletSends.concat(root.detachedNamesActions), "signal_milestone", s.id, s.address_base58 || s.address)
                || Logic.isActionBlockedByDetached(root.detachedNamesActions, "signal", s.id, s.address_base58 || s.address)) {
            say(Logic.DETACHED_ACTION_BLOCKED_LINE, true)
            return
        }
        if (isWalletSigner()) {
            var amtDisp = s.tranches && s.tranches[index] !== undefined
                ? (Logic.isNative(s.token)
                    ? Logic.lezText(s.tranches[index], root.nativeDecimals)
                    : Logic.tokenAmountOf(s.tranches[index], s))
                : ""
            askGrave("signal", s, { index: index, amountDisplay: amtDisp })
            return
        }
        namesWrite("signal:" + s.id + ":" + index, "signal_call", [Logic.scheduleArg(s), String(index)], function(built, v) {
            var tx = Logic.requestTx(v)
            var sigRef = Logic.scheduleRef(s, built.schedule_address || s.address_base58 || s.address)
            say("Unlocked milestone " + (index + 1) + " of " + (sigRef ? "schedule " + sigRef : "this schedule") + ": " + built.amount_display + (tx ? " · transaction " + Logic.short(tx) : "") + ".", false, Logic.nextLine("signal"), false, tx, true)
        }, null, s)
    }

    // ── Screen ──────────────────────────────────────────────────────────────────────

    Rectangle { anchors.fill: parent; color: look.slate }

    // ── The left menu (a wide window) ─────────────────────────────────────────────────
    Rectangle {
        id: sideMenu
        visible: root.wide && root.menuShown
        anchors { left: parent.left; top: parent.top; bottom: parent.bottom }
        width: visible ? 216 : 0
        color: look.card
        Rectangle { anchors { right: parent.right; top: parent.top; bottom: parent.bottom } width: 1; color: look.line }
        ColumnLayout {
            anchors { left: parent.left; right: parent.right; top: parent.top; leftMargin: 14; rightMargin: 14; topMargin: 40 }
            spacing: 6
            Text { textFormat: Text.PlainText; text: "Vest"; color: look.dim; font.family: look.sans; font.pixelSize: look.px(14); font.weight: Font.DemiBold; Layout.leftMargin: 10; Layout.bottomMargin: 6 }
            Repeater {
                model: root.menu
                delegate: MenuItem {
                    required property var modelData
                    objectName: root.wide ? "vest.menu-" + modelData.key : ""
                    Layout.fillWidth: true
                    label: modelData.label
                    count: modelData.count
                    active: root.tab === modelData.key
                    onPressed: root.tab = modelData.key
                }
            }
            Link { objectName: root.wide ? "vest.refreshLink" : ""; look: root.look; Layout.leftMargin: 10; Layout.topMargin: 10; visible: root.chainOpen; text: root.loading ? "Reading…" : "Refresh"; onPressed: if (!root.loading) root.refresh() }
        }
    }

    Flickable {
        id: page
        anchors { left: sideMenu.visible ? sideMenu.right : parent.left; right: parent.right; top: parent.top; bottom: parent.bottom }
        contentHeight: column.implicitHeight + 80
        clip: true
        boundsBehavior: Flickable.StopAtBounds

        ColumnLayout {
            id: column
            x: sideMenu.visible ? 40 : page.width >= 600 ? look.edge : 24
            y: 40
            width: Math.min(page.width - 2 * x, look.pageWidth)
            spacing: 16

            RowLayout {
                Layout.fillWidth: true
                spacing: 16
                PageHeader {
                    look: root.look
                    title: "Vest"
                    sentence: "Pay tokens out over time, or claim what has unlocked for you."
                    runsOnPrefix: "Runs on"
                    network: root.networkName !== "" ? Logic.clean(root.networkName) : ""
                    networkDetail: root.info && root.info.network && root.info.network.rpc ? Logic.hostOf(root.info.network.rpc) : ""
                }
                Link { objectName: "vest.stepsLink"; look: root.look; Layout.alignment: Qt.AlignTop; visible: root.activeSigner === "names" && !root.showGuide; text: "Steps"; onPressed: root.guideOpen = true }
                Link { objectName: "vest.settingsLink"; look: root.look; Layout.alignment: Qt.AlignTop; visible: !root.menuShown && root.tab !== "settings"; text: "Settings"; onPressed: root.tab = "settings" }
                Link { objectName: "vest.settingsBackLink"; look: root.look; Layout.alignment: Qt.AlignTop; visible: !root.menuShown && root.tab === "settings"; text: "Back"; onPressed: root.tab = "claimable" }
            }
            Body {
                objectName: "vest.readOnlyTopLine"
                visible: Logic.readOnlyTopLine(root.hasSigner) !== ""
                color: look.dim
                text: Logic.readOnlyTopLine(root.hasSigner)
            }

            // ── Active private-claim proof (shown after reload or when away from the claim sheet) ──
            Card {
                objectName: "vest.walletProvingCard"
                visible: root.walletPrivateJob !== null && (root.confirm === null || !root.receiving || String(root.confirm.id) !== root.walletPrivateJob.scheduleId)
                Heading { text: "Private claim proving" }
                Body {
                    objectName: "vest.walletProvingResumeLine"
                    text: root.walletPrivateJob !== null
                        ? (root.walletPrivateJob.txHash
                            ? Logic.walletSendingLine(root.walletPrivateJob.startedAt, root.tick, root.walletPrivateJob.pollNote, "", root.walletPrivateJob.txHash, root.walletPrivateJob.includedBlock, root.walletPrivateJob.confirmations, root.walletPrivateJob.finalityDepth, root.currentScanTip)
                            : Logic.walletProvingLine(root.walletPrivateJob.startedAt, root.tick, root.walletPrivateJob.pollNote))
                        : ""
                    color: look.ink
                    font.weight: Font.Medium
                }
                Flow {
                    visible: !!(root.walletPrivateJob && root.walletPrivateJob.txHash) || (root.walletPrivateJob !== null && Logic.canStopWaiting(root.walletPrivateJob, root.tick))
                    Layout.fillWidth: true
                    spacing: 12
                    Link {
                        look: root.look
                        visible: !!(root.walletPrivateJob && root.walletPrivateJob.txHash)
                        text: Logic.copyLinkText("Copy transaction id", "Transaction id", root.copiedKey === "privTx:" + (root.walletPrivateJob ? root.walletPrivateJob.txHash : ""))
                        onPressed: root.copy(root.walletPrivateJob ? root.walletPrivateJob.txHash : "", "privTx:" + (root.walletPrivateJob ? root.walletPrivateJob.txHash : ""))
                    }
                    Link {
                        objectName: "vest.walletProvingCardStopWaitingLink"
                        look: root.look
                        visible: root.walletPrivateJob !== null && Logic.canStopWaiting(root.walletPrivateJob, root.tick)
                        text: "Stop waiting here"
                        onPressed: root.detachCurrentSend(root.walletPrivateJob)
                    }
                }
                Body {
                    visible: root.walletPrivateJob !== null && Logic.canStopWaiting(root.walletPrivateJob, root.tick)
                    text: Logic.STOP_WAITING_NOTE
                    color: look.dim
                }
            }

            // ── Active wallet-folder send (shown after reopen or when away from the action) ──
            Card {
                objectName: "vest.walletSendingCard"
                visible: root.walletSendJob !== null && !root.walletSendInlineShown
                Heading { text: root.walletSendJob !== null ? Logic.walletSendHeading(root.walletSendJob.kind) : "" }
                WalletSendStatus {
                    job: root.walletSendJob
                    lineObjectName: "vest.walletSendingLine"
                }
            }

            // ── Active Names Wallet finality watch (shown after reopen, without signer, or away from its row) ──
            Card {
                objectName: "vest.namesPendingCard"
                visible: root.pendingAction !== null && !!root.pendingAction.tx && !root.pendingActionResultVisible
                Heading { text: root.pendingAction !== null ? Logic.walletSendHeading(root.pendingAction.kind) : "" }
                Body {
                    objectName: "vest.namesPendingCardLine"
                    text: root.pendingAction !== null ? Logic.namesPendingStatusLine(root.pendingAction, root.currentScanTip) : ""
                    color: look.ink
                    font.weight: Font.Medium
                }
                Body {
                    visible: !!(root.pendingAction && root.pendingAction.nextWaiting)
                    text: root.pendingAction ? (root.pendingAction.nextWaiting || "") : ""
                    color: look.dim
                }
                Flow {
                    Layout.fillWidth: true
                    spacing: 12
                    Link {
                        objectName: "vest.namesPendingCardCopyTx"
                        look: root.look
                        visible: !!(root.pendingAction && root.pendingAction.tx)
                        text: Logic.copyLinkText("Copy transaction id", "Transaction id", root.copiedKey === "paTx:" + (root.pendingAction ? root.pendingAction.tx : ""))
                        onPressed: root.copy(root.pendingAction ? root.pendingAction.tx : "", "paTx:" + (root.pendingAction ? root.pendingAction.tx : ""))
                    }
                    Link {
                        objectName: "vest.namesPendingCardStopWaiting"
                        look: root.look
                        visible: root.pendingAction !== null && Logic.canStopWaiting(root.pendingAction, root.tick)
                        text: "Stop waiting here"
                        onPressed: root.detachPendingAction()
                    }
                }
                Body {
                    visible: root.pendingAction !== null && Logic.canStopWaiting(root.pendingAction, root.tick)
                    text: Logic.STOP_WAITING_NOTE
                    color: look.dim
                }
            }

            // ── Compact signer banner (read-only view, other zone, or locked wallet folder) ──
            Card {
                objectName: "vest.signerBanner"
                visible: root.banner !== null && !root.showGuide && root.tab !== "settings"
                Heading { text: root.banner ? root.banner.title : "" }
                Body { text: root.banner ? root.banner.body : ""; color: root.banner && root.banner.mode === "locked" ? look.ink : look.dim }

                // Locked wallet folder: enter password to unlock (never an error on restart).
                ColumnLayout {
                    visible: !!(root.banner && root.banner.mode === "locked")
                    Layout.fillWidth: true
                    spacing: 8
                    Field {
                        id: bannerLockedPassword
                        objectName: "vest.bannerLockedPassword"
                        look: root.look
                        Layout.fillWidth: true
                        secret: true
                        hint: "Wallet password"
                        onAccepted: if (root.provingLock.canOpenFolder) root.openWalletFolder(root.walletDirInput, bannerLockedPassword.text)
                    }
                    Body { text: Logic.WALLET_FOLDER_WARNING }
                    Flow {
                        Layout.fillWidth: true
                        spacing: 12
                        Action {
                            objectName: "vest.bannerUnlockButton"
                            look: root.look; strong: true; changes: true; busy: root.busy || root.walletOpening
                            enabledNow: root.provingLock.canOpenFolder
                            label: "Unlock"
                            busyLabel: "Opening…"
                            working: root.walletOpening
                            onPressed: root.openWalletFolder(root.walletDirInput, bannerLockedPassword.text)
                        }
                        Link { objectName: "vest.bannerStopFolderLink"; look: root.look; height: 38; verticalAlignment: Text.AlignVCenter; enabled: root.provingLock.canCloseFolder; opacity: enabled ? 1 : 0.55; text: "Stop using this folder"; onPressed: if (root.provingLock.canCloseFolder) root.closeWalletFolder() }
                        Link { objectName: "vest.bannerConnectNamesLink"; look: root.look; height: 38; verticalAlignment: Text.AlignVCenter; enabled: root.provingLock.canChangeSigner; opacity: enabled ? 1 : 0.55; text: "Connect Names Wallet"; onPressed: if (root.provingLock.canChangeSigner) root.chooseConnectNames() }
                    }
                }

                // Read-only / missing / other-zone: two signer choices in one wrapping row.
                Flow {
                    visible: !!(root.banner && root.banner.mode !== "locked")
                    Layout.fillWidth: true
                    spacing: 12
                    Action {
                        objectName: "vest.bannerConnectNamesButton"
                        look: root.look; strong: !root.walletSetupOpen
                        enabledNow: root.provingLock.canChangeSigner
                        label: "Connect Names Wallet"
                        busyLabel: Logic.CHECKING_NAMES_LABEL
                        working: root.connecting
                        onPressed: root.chooseConnectNames()
                    }
                    Action {
                        objectName: "vest.bannerWalletFolderButton"
                        look: root.look; strong: root.walletSetupOpen
                        enabledNow: root.provingLock.canChangeSigner
                        label: "Use a LEZ wallet folder"
                        onPressed: root.walletSetupOpen ? (root.walletSetupOpen = false) : root.openWalletSetup()
                    }
                    Link { objectName: "vest.bannerSettingsLink"; look: root.look; height: 38; verticalAlignment: Text.AlignVCenter; text: "Network settings"; onPressed: root.tab = "settings" }
                }

                // Inline LEZ wallet folder setup panel inside the banner.
                ColumnLayout {
                    objectName: "vest.bannerWalletSetup"
                    visible: !!(root.banner && root.banner.mode !== "locked" && root.walletSetupOpen)
                    Layout.fillWidth: true
                    Layout.topMargin: 4
                    spacing: 8
                    Label { text: "Wallet folder" }
                    Field {
                        id: bannerWalletDir
                        objectName: "vest.bannerWalletDir"
                        look: root.look
                        Layout.fillWidth: true
                        code: true
                        hint: Logic.WALLET_FOLDER_HINT
                        text: root.walletDirInput
                    }
                    Label { text: "Password (optional)" }
                    Field {
                        id: bannerWalletPassword
                        objectName: "vest.bannerWalletPassword"
                        look: root.look
                        Layout.fillWidth: true
                        secret: true
                        hint: "Leave empty if the folder is not encrypted"
                        onAccepted: if (root.provingLock.canOpenFolder) root.openWalletFolder(bannerWalletDir.text, bannerWalletPassword.text)
                    }
                    Body { objectName: "vest.bannerWalletWarning"; text: Logic.WALLET_FOLDER_WARNING }
                    Flow {
                        Layout.fillWidth: true
                        spacing: 12
                        Action {
                            objectName: "vest.bannerOpenFolderButton"
                            look: root.look; strong: true; changes: true; busy: root.busy || root.walletOpening
                            enabledNow: root.provingLock.canOpenFolder
                            label: "Open"
                            busyLabel: "Opening…"
                            working: root.walletOpening
                            onPressed: root.openWalletFolder(bannerWalletDir.text, bannerWalletPassword.text)
                        }
                        Link {
                            objectName: "vest.bannerCancelFolderLink"
                            look: root.look; height: 38; verticalAlignment: Text.AlignVCenter
                            text: "Cancel"
                            onPressed: { bannerWalletPassword.text = ""; root.walletSetupOpen = false; root.walletError = "" }
                        }
                    }
                }
                Body {
                    objectName: "vest.bannerWalletError"
                    visible: root.walletError !== ""
                    color: look.alarm
                    text: root.walletError
                }
                Body {
                    objectName: "vest.bannerConnectError"
                    visible: root.connectError !== "" && !root.walletSetupOpen
                    color: look.alarm
                    text: root.connectError
                }
                Flow {
                    visible: root.connectError !== "" && !root.walletSetupOpen && (Logic.showOpenNamesOnConnectError(root.connectErrorKind, root.namesInstallState, root.namesState) || root.connectErrorKind !== "not_installed")
                    Layout.fillWidth: true
                    spacing: 16
                    Action {
                        objectName: "vest.bannerOpenNamesButton"
                        visible: Logic.showOpenNamesOnConnectError(root.connectErrorKind, root.namesInstallState, root.namesState)
                        look: root.look
                        label: "Open Names Wallet"
                        busyLabel: "Opening Names Wallet…"
                        working: root.openingNames
                        onPressed: root.openNamesWallet()
                    }
                    Link {
                        objectName: "vest.bannerConnectRetryLink"
                        visible: root.connectErrorKind !== "not_installed"
                        look: root.look; height: 38; verticalAlignment: Text.AlignVCenter
                        text: "Check again"
                        onPressed: root.connectNames()
                    }
                }
            }
            Card {
                visible: root.namesState === "choose" && root.tab !== "settings"
                Heading { text: "Which wallet should Vest use?" }
                Body { text: "More than one wallet is installed. Vest remembers your choice; you can change it in Settings." }
                Repeater {
                    model: root.namesState === "choose" ? wallet.wallets : []
                    delegate: Choice {
                        required property var modelData
                        Layout.fillWidth: true
                        label: Logic.clean(modelData.display_name)
                        detail: Logic.clean(modelData.module)
                        chosen: false
                        onPressed: wallet.chooseWallet(modelData.module)
                    }
                }
            }
            // ── Steps: what to do, one at a time ─────────────────────────────────────
            // The first screen: pick what you came to do, then numbered steps. The step you are
            // on says what to do and holds its button (step 1: connect Names Wallet).
            Card {
                visible: root.showGuide
                Heading { text: "What do you want to do?" }
                Flow {
                    Layout.fillWidth: true
                    spacing: 8
                    ChoiceInline { objectName: "vest.roleReceive"; label: "Claim tokens sent to me"; chosen: root.guideRole === "receive"; onPressed: root.pickRole("receive") }
                    ChoiceInline { objectName: "vest.rolePay"; label: "Pay someone over time"; chosen: root.guideRole === "pay"; onPressed: root.pickRole("pay") }
                }
                Repeater {
                    model: Logic.guideSteps(root.guideRole, root.guideRole === "pay" ? root.payAt : root.receiveAt)
                    delegate: RowLayout {
                        id: step
                        required property var modelData
                        readonly property bool now: modelData.state === "now"
                        Layout.fillWidth: true
                        Layout.topMargin: 6
                        spacing: 12
                        Rectangle {
                            Layout.alignment: Qt.AlignTop
                            Layout.preferredWidth: look.px(24); Layout.preferredHeight: look.px(24); radius: width / 2
                            color: step.now ? look.brass : "transparent"
                            border.width: 1
                            border.color: step.modelData.state === "later" ? look.line : look.brass
                            Text { anchors.centerIn: parent; textFormat: Text.PlainText; text: step.modelData.state === "done" ? "✓" : String(step.modelData.n); color: step.now ? look.slate : look.ink; font.family: look.sans; font.pixelSize: look.px(13); font.weight: Font.DemiBold }
                        }
                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 6
                            Text {
                                objectName: "vest.step-" + step.modelData.n
                                textFormat: Text.PlainText
                                Layout.fillWidth: true
                                text: step.modelData.text
                                color: step.modelData.state === "later" ? look.dim : look.ink
                                font.family: look.sans
                                font.pixelSize: look.px(16)
                                font.weight: step.now ? Font.DemiBold : Font.Normal
                                wrapMode: Text.Wrap
                            }
                            Body {
                                visible: step.now
                                text: step.modelData.n === 1 && root.namesState === "asking"
                                    ? "Names Wallet is open with the request: tick the accounts you use for Vest and approve. You come back here after."
                                    : step.modelData.detail
                            }
                            Body {
                                visible: step.now && step.modelData.n === 2 && root.guideRole === "pay" && !root.canWrite && root.connected
                                text: Logic.NAMES_CANT_PAY
                            }
                            Flow {
                                visible: step.now && step.modelData.n === 1
                                Layout.fillWidth: true
                                spacing: 16
                                Action {
                                    objectName: "vest.connectButton"
                                    look: root.look; strong: true
                                    label: "Connect"
                                    busyLabel: root.connecting ? "Checking Names Wallet…" : "Waiting for you in Names…"
                                    working: root.connecting || root.namesState === "asking"
                                    onPressed: root.connectNames()
                                }
                                Link { objectName: "vest.askingCheckAgainLink"; look: root.look; height: 38; verticalAlignment: Text.AlignVCenter; visible: root.namesState === "asking"; text: "Check again"; onPressed: root.readNames() }
                                Link { objectName: "vest.guideUseWalletFolderLink"; look: root.look; height: 38; verticalAlignment: Text.AlignVCenter; visible: !root.hasSigner; text: "Use a LEZ wallet folder"; onPressed: root.openWalletFolderSettings() }
                            }
                            Body {
                                objectName: "vest.connectError"
                                visible: step.now && step.modelData.n === 1 && root.connectError !== ""
                                color: look.alarm
                                text: root.connectError
                            }
                            Flow {
                                visible: step.now && step.modelData.n === 1 && root.connectError !== "" && (Logic.showOpenNamesOnConnectError(root.connectErrorKind, root.namesInstallState, root.namesState) || root.connectErrorKind !== "not_installed")
                                Layout.fillWidth: true
                                spacing: 16
                                Action {
                                    objectName: "vest.openNamesButton"
                                    visible: Logic.showOpenNamesOnConnectError(root.connectErrorKind, root.namesInstallState, root.namesState)
                                    look: root.look
                                    label: "Open Names Wallet"
                                    busyLabel: "Opening Names Wallet…"
                                    working: root.openingNames
                                    onPressed: root.openNamesWallet()
                                }
                                Link {
                                    objectName: "vest.connectRetryLink"
                                    visible: root.connectErrorKind !== "not_installed"
                                    look: root.look; height: 38; verticalAlignment: Text.AlignVCenter
                                    text: "Check again"
                                    onPressed: root.connectNames()
                                }
                            }
                        }
                    }
                }
                Flow {
                    Layout.fillWidth: true
                    Layout.topMargin: 4
                    spacing: 20
                    Action { objectName: "vest.hideStepsButton"; look: root.look; label: "Hide the steps"; visible: root.connected; onPressed: root.finishGuide() }
                    Link {
                        objectName: "vest.guideLink"
                        look: root.look
                        width: parent ? Math.min(implicitWidth, parent.width) : implicitWidth
                        height: Math.max(38, implicitHeight)
                        wrapMode: Text.Wrap
                        verticalAlignment: Text.AlignVCenter
                        text: "Read the full guide (opens your browser)"
                        onPressed: {
                            root.resultAt = ""
                            root.resultFor = ""
                            if (Qt.openUrlExternally(Logic.GUIDE_URL)) root.say("The guide opened in your browser.")
                            else root.say("Couldn't open your browser. The guide is at " + Logic.GUIDE_URL, true)
                        }
                    }
                }
            }

            // A narrow window: the menu as a row at the top.
            Flow {
                visible: !root.wide && root.menuShown
                Layout.fillWidth: true
                spacing: 8
                Repeater {
                    model: root.menu
                    delegate: MenuItem {
                        required property var modelData
                        objectName: !root.wide ? "vest.menu-" + modelData.key : ""
                        label: modelData.label
                        count: modelData.count
                        active: root.tab === modelData.key
                        inline: true
                        onPressed: root.tab = modelData.key
                    }
                }
                Link { objectName: !root.wide ? "vest.refreshLink" : ""; look: root.look; height: 36; verticalAlignment: Text.AlignVCenter; visible: root.chainOpen; text: root.loading ? "Reading…" : "Refresh"; onPressed: if (!root.loading) root.refresh() }
            }

            // Looking for schedules on the chain: a quiet line, and one when new ones arrive.
            Body {
                objectName: "vest.hiddenNonCanonical"
                visible: root.chainOpen && root.hiddenSchedulesText !== ""
                text: root.hiddenSchedulesText
            }
            // These come and go by themselves. On Paying out they sit under the form, so they never
            // move its fields and buttons while someone types or taps.
            ColumnLayout { id: chainLinesTop; visible: root.chainLinesShown && root.tab !== "pay"; Layout.fillWidth: true; spacing: 0 }
            ColumnLayout {
                id: chainLines
                parent: root.tab === "pay" ? chainLinesUnderForm : chainLinesTop
                Layout.fillWidth: true
                spacing: 16
                Text {
                    objectName: "vest.scanStatus"
                    textFormat: Text.PlainText
                    visible: root.chainOpen && root.scanText !== "" && root.scanProblem === "" && !root.receiveScanWaiting
                    Layout.fillWidth: true
                    text: root.scanText
                    color: look.dim
                    font.family: look.sans
                    font.pixelSize: look.px(14)
                    wrapMode: Text.Wrap
                }
                Text {
                    objectName: "vest.earlierScanStatus"
                    textFormat: Text.PlainText
                    visible: root.chainOpen && root.earlierScanText !== "" && root.scanProblem === "" && !root.receiveScanWaiting
                    Layout.fillWidth: true
                    text: root.earlierScanText
                    color: look.dim
                    font.family: look.sans
                    font.pixelSize: look.px(12)
                    wrapMode: Text.Wrap
                }
                Text {
                    objectName: "vest.scanProblem"
                    textFormat: Text.PlainText
                    visible: root.chainOpen && root.scanProblem !== ""
                    Layout.fillWidth: true
                    text: Logic.scanProblemLine(root.scanProblem)
                    color: look.dim
                    font.family: look.sans
                    font.pixelSize: look.px(14)
                    wrapMode: Text.Wrap
                }
                Text {
                    objectName: "vest.listStillLoading"
                    textFormat: Text.PlainText
                    visible: root.chainOpen && root.listQuietLine !== ""
                    Layout.fillWidth: true
                    text: root.listQuietLine
                    color: look.dim
                    font.family: look.sans
                    font.pixelSize: look.px(14)
                    wrapMode: Text.Wrap
                }
            }
            RowLayout {
                visible: root.chainOpen && root.newText !== ""
                Layout.fillWidth: true
                spacing: 12
                Text { textFormat: Text.PlainText; Layout.fillWidth: true; text: root.newText; color: look.ink; font.family: look.sans; font.pixelSize: look.px(15); font.weight: Font.DemiBold; wrapMode: Text.Wrap }
                Link { objectName: "vest.newBannerHide"; look: root.look; text: "Hide"; onPressed: root.newFound = [] }
            }
            Card {
                id: resumedNamesCard
                objectName: "vest.resumedNamesRequestCard"
                readonly property var activeReq: (root.claimRequest !== null && !(root.confirm && root.confirm.isPrivate) && !claimSheet.visible && (root.claimRequest.state === "pending" || root.claimRequest.resumed === true))
                    ? root.claimRequest
                    : ((root.writeRequest !== null && root.writeRequest.resumed === true) ? root.writeRequest : null)
                readonly property string activeWhat: activeReq === root.claimRequest
                    ? (root.claimRequest && root.claimRequest.isSetup ? "the holding set-up" : "the claim")
                    : (root.writeRequest && root.writeRequest.what ? root.writeRequest.what : "the request")
                visible: activeReq !== null
                Heading { text: "Pending Names Wallet request" }
                Body {
                    objectName: "vest.resumedNamesStatusLine"
                    text: resumedNamesCard.activeReq ? Logic.requestLine(resumedNamesCard.activeReq, resumedNamesCard.activeWhat) : ""
                    color: look.ink
                }
                Flow {
                    Layout.fillWidth: true
                    spacing: 12
                    Action {
                        objectName: "vest.resumedNamesOpenButton"
                        visible: !!(resumedNamesCard.activeReq && resumedNamesCard.activeReq.state === "pending")
                        look: root.look
                        label: "Open Names Wallet"
                        busyLabel: "Opening Names Wallet…"
                        working: root.openingNames
                        onPressed: root.openNamesWallet()
                    }
                    Link {
                        objectName: "vest.resumedNamesWithdrawLink"
                        look: root.look; height: 38; verticalAlignment: Text.AlignVCenter
                        visible: !!(resumedNamesCard.activeReq && resumedNamesCard.activeReq.state === "pending")
                        text: "Withdraw the request"
                        onPressed: root.withdrawResumedNamesRequest()
                    }
                }
            }

            // ── Claimable and Unvested: schedules paying you ────────────────────────────
            Text {
                objectName: "vest.actingFor"
                textFormat: Text.PlainText
                visible: root.receiving && root.hasSigner && root.actingForText !== ""
                Layout.fillWidth: true
                text: root.actingForText
                color: look.dim
                font.family: look.sans
                font.pixelSize: look.px(14)
                wrapMode: Text.Wrap
            }
            Card {
                objectName: "vest.scanWaitCard"
                visible: root.receiveScanWaiting
                Heading { text: Logic.scanWaitLine(root.scan || root.scanSeen) }
                Body { text: root.hasSigner ? "Vest reads the chain for schedules paying your accounts. This takes a few minutes after you connect; they show up here as they are found." : "Vest reads the chain for schedules. They show up here as they are found." }
            }
            Card {
                visible: root.tab === "claimable" && root.chainOpen && root.scanDone && !root.loading && !root.listPending && root.claimableSchedules.length === 0
                Heading { text: Logic.claimableEmptyHeading(root.hasSigner) }
                Body {
                    text: !root.hasSigner
                        ? Logic.READ_ONLY_CLAIMABLE_NOTE
                        : (root.unvestedSchedules.length > 0
                            ? Logic.grouped(String(root.unvestedSchedules.length)) + (root.unvestedSchedules.length === 1 ? " schedule pays you later" : " schedules pay you later") + ": see Unvested for when."
                            : "When a schedule has unlocked tokens, it shows up here. Vest finds schedules on the chain by itself.")
                }
            }
            Card {
                visible: root.tab === "unvested" && root.chainOpen && root.scanDone && !root.loading && !root.listPending && root.unvestedSchedules.length === 0 && root.closedSchedules.length === 0
                Heading { text: "No schedules on their way to you" }
                Body { text: "Vest looks on the chain for schedules and lists them here until they unlock. If someone set one up and it isn't here, add it with its schedule code below." }
            }

            Card {
                visible: root.tab === "claimable" && root.claimableSchedules.length > 0
                Heading { objectName: "vest.claimableHeading"; text: Logic.claimableHeading(root.hasSigner) }
                Body { objectName: "vest.readOnlyClaimableNote"; visible: !root.hasSigner; text: Logic.READ_ONLY_CLAIMABLE_NOTE }
                Repeater {
                    model: root.tab === "claimable" ? root.claimableSchedules : []
                    delegate: Choice {
                        required property var modelData
                        objectName: "vest.claimableRow-" + modelData.id
                        Layout.fillWidth: true
                        selectable: root.hasSigner
                        label: Logic.scheduleTitle(modelData) + " from " + Logic.fromName(modelData, root.names)
                        mark: Logic.deploymentLabel(modelData)
                        detail: Logic.rowState(modelData, root.pendingClaimState, root.hasSigner)
                        chosen: root.hasSigner && !!root.selected && String(root.selected.id) === String(modelData.id)
                        onPressed: root.selectRecipientRow(modelData.id)
                    }
                }
            }

            Card {
                visible: root.tab === "unvested" && root.unvestedSchedules.length > 0
                Heading { text: "Still unvested" }
                Body { objectName: "vest.unvestedSubtitle"; text: Logic.unvestedSubtitle(root.hasSigner) }
                Repeater {
                    model: root.tab === "unvested" ? root.unvestedSchedules : []
                    delegate: Choice {
                        required property var modelData
                        objectName: "vest.unvestedRow-" + modelData.id
                        readonly property var row: Logic.unvestedRow(modelData, root.names, root.viewTime())
                        Layout.fillWidth: true
                        selectable: root.hasSigner
                        label: row.label
                        detail: row.detail
                        mark: Logic.deploymentLabel(modelData)
                        chosen: root.hasSigner && !!root.selected && String(root.selected.id) === String(modelData.id)
                        onPressed: root.selectRecipientRow(modelData.id)
                    }
                }
            }

            Card {
                visible: root.tab === "unvested" && root.closedSchedules.length > 0
                Heading { text: "Finished" }
                Body { text: "Fully claimed, or cancelled with nothing left to claim." }
                Repeater {
                    model: root.tab === "unvested" ? root.closedSchedules : []
                    delegate: Choice {
                        required property var modelData
                        objectName: "vest.closedRow-" + modelData.id
                        Layout.fillWidth: true
                        selectable: root.hasSigner
                        label: Logic.scheduleTitle(modelData) + " from " + Logic.fromName(modelData, root.names)
                        mark: Logic.deploymentLabel(modelData)
                        detail: Logic.rowState(modelData, root.pendingClaimState, root.hasSigner)
                        chosen: root.hasSigner && !!root.selected && String(root.selected.id) === String(modelData.id)
                        onPressed: root.selectRecipientRow(modelData.id)
                    }
                }
            }

            Card {
                id: receiveDetailCard
                visible: root.receiving && root.selected !== null
                // Job J #3 + Job V #19: keep scroll anchored to the open detail card (and any open
                // action sheet) while the scan inserts new rows into the list above it.
                property real lastAnchoredY: -1
                property real pendingAnchorDelta: 0
                property bool pendingAnchorActive: false
                readonly property bool anchorSheetActive: visible && (
                    (root.confirm !== null && !!root.selected && String(root.confirm.id) === String(root.selected.id))
                    || (root.walletTransferSheet !== null && !!root.selected && String(root.walletTransferSheet.id) === String(root.selected.id))
                    || (root.addTokenSheet !== null && root.addTokenSheet.source === "receive")
                )
                readonly property bool detailShown: visible
                function resetAnchor() {
                    pendingAnchorDelta = 0
                    pendingAnchorActive = false
                    lastAnchoredY = -1
                }
                function syncAnchor() {
                    pendingAnchorDelta = 0
                    pendingAnchorActive = false
                    lastAnchoredY = visible ? y : -1
                }
                function flushDetailAnchor() {
                    var delta = pendingAnchorDelta
                    var active = pendingAnchorActive
                    pendingAnchorDelta = 0
                    pendingAnchorActive = false
                    if (!visible || !active || Math.abs(delta) < 0.5) return
                    var targetY = Logic.anchoredScrollY(page.contentY, delta, page.height, page.contentHeight)
                    if (targetY !== null) page.contentY = targetY
                }
                onDetailShownChanged: {
                    resetAnchor()
                    if (detailShown) Qt.callLater(receiveDetailCard.syncAnchor)
                }
                onAnchorSheetActiveChanged: {
                    if (anchorSheetActive && visible && lastAnchoredY < 0) lastAnchoredY = y
                }
                onYChanged: {
                    if (visible && lastAnchoredY >= 0) {
                        var delta = y - lastAnchoredY
                        if (Math.abs(delta) >= 0.5) {
                            var prevTop = column.y + lastAnchoredY
                            var prevBottom = prevTop + height
                            if (pendingAnchorActive || Logic.shouldAnchorDetailScroll(prevTop, prevBottom, page.contentY, page.height, anchorSheetActive)) {
                                pendingAnchorActive = true
                                pendingAnchorDelta += delta
                                Qt.callLater(receiveDetailCard.flushDetailAnchor)
                            }
                        }
                    }
                    if (visible && lastAnchoredY >= 0) lastAnchoredY = y
                }
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 12
                    Heading { text: root.selected ? Logic.scheduleHeading(root.selected) : ""; Layout.fillWidth: true }
                    Link {
                        objectName: "vest.backToListLink"
                        look: root.look
                        visible: root.shownSchedules.length > 1
                        text: "Back to list"
                        onPressed: page.contentY = 0
                    }
                }
                Body { objectName: "vest.detailMark"; visible: !!root.selected && Logic.deploymentLabel(root.selected) !== ""; text: root.selected ? Logic.deploymentLabel(root.selected) : "" }
                Body { objectName: "vest.detailStatusLine"; visible: !!root.selected && Logic.statusLine(root.selected, root.pendingClaimState) !== ""; text: root.selected ? Logic.statusLine(root.selected, root.pendingClaimState) : ""; color: look.ink }
                Body {
                    visible: !!root.selected && Logic.receiveCategory(root.selected, root.pendingClaimState) === "unvested"
                    text: root.selected ? Logic.untilLine(root.selected, root.viewTime()) : ""
                    color: look.ink
                    font.weight: Font.DemiBold
                }
                ColumnLayout {
                    visible: !!root.selected && !Logic.isNative(root.selected.token)
                    Layout.fillWidth: true
                    spacing: 4
                    FactRow {
                        objectName: "vest.detailToken"
                        look: root.look; key: "Token"; monospace: true
                        value: root.selected ? Logic.tokenDetailFullText(root.selected) : ""
                    }
                    Flow {
                        Layout.fillWidth: true
                        spacing: 12
                        Link {
                            objectName: "vest.detailCopyTokenLink"
                            look: root.look
                            text: Logic.copyLinkText("Copy token id", "Token id", !!root.selected && root.copiedKey === "detailToken:" + root.selected.id)
                            onPressed: root.copy(Logic.base58Of(root.selected.token_base58 || root.selected.token), "detailToken:" + root.selected.id)
                        }
                    }
                }
                FactRow { look: root.look; key: "Total"; visible: !!root.selected && Logic.receiveCategory(root.selected, root.pendingClaimState) === "unvested"; value: root.selected ? root.selected.total_display : "" }
                FactRow {
                    look: root.look; key: root.hasSigner ? "Claimable now" : "Unlocked"
                    visible: !!root.selected && Logic.receiveCategory(root.selected, root.pendingClaimState) === "claimable" && Logic.above(root.selected.claimable || "0", "0")
                    value: root.selected ? root.selected.claimable_display + (root.selected.cancelled ? " (unlocked before the cancel)" : "") : ""
                }
                FactRow { look: root.look; key: "Claimed"; value: root.selected ? root.selected.claimed_display + (root.selected.cancelled ? "" : " of " + root.selected.total_display) : "" }
                FactRow { look: root.look; key: "Still locked"; visible: !!root.selected && !Logic.isClosed(root.selected); value: root.selected ? root.selected.locked_display : "" }
                FactRow { look: root.look; key: "Next"; visible: !!root.selected && !Logic.isClosed(root.selected); value: root.selected ? Logic.nextUnlockLive(root.selected, root.viewTime(), root.countdownNow()).text : "" }
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 4
                    FactRow { look: root.look; Layout.fillWidth: true; key: "From"; value: root.selected ? (root.fromFull ? Logic.base58Of(root.selected.creator) : (Logic.nameOf(root.selected.creator, root.names) || Logic.short(Logic.base58Of(root.selected.creator)))) : ""; monospace: root.fromFull }
                    Flow {
                        Layout.fillWidth: true
                        spacing: 12
                        Link { look: root.look; visible: !!root.selected; text: root.fromFull ? "Hide" : "Show"; onPressed: root.fromFull = !root.fromFull }
                        Link { look: root.look; visible: !!root.selected; text: Logic.copyLinkText("Copy", "Address", !!root.selected && root.copiedKey === "creator:" + root.selected.id); onPressed: root.copy(Logic.base58Of(root.selected.creator), "creator:" + root.selected.id) }
                        Link { look: root.look; visible: !!root.selected && root.activeSigner === "names"; text: "Open in Names"; onPressed: wallet.show(Logic.nameOf(root.selected.creator, root.names) || Logic.base58Of(root.selected.creator), function(r) { if (!r || !r.ok) { root.resultAt = ""; root.say("Names Wallet couldn't open it" + (r && r.error ? ": " + r.error : "") + ".", true) } }) }
                    }
                }
                ColumnLayout {
                    visible: !!(root.selected && root.selected.address)
                    Layout.fillWidth: true
                    spacing: 4
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 16
                        Text { textFormat: Text.PlainText; text: "Schedule code"; color: look.dim; font.family: look.sans; font.pixelSize: look.px(14); Layout.preferredWidth: column.width >= 520 ? look.px(132) : -1 }
                        Text { textFormat: Text.PlainText; Layout.fillWidth: true; wrapMode: Text.WrapAnywhere; text: root.selected && root.selected.address ? Logic.short(Logic.base58Of(root.selected.address)) : ""; color: look.ink; font.family: look.mono; font.pixelSize: look.px(13) }
                    }
                    Flow {
                        Layout.fillWidth: true
                        spacing: 12
                        Link { objectName: "vest.copyScheduleCodeLink"; look: root.look; text: Logic.copyLinkText("Copy schedule code", "Schedule code", !!root.selected && root.copiedKey === "code:" + root.selected.id); onPressed: root.copy(Logic.scheduleShareCode(root.selected.address, root.selected.token), "code:" + root.selected.id) }
                    }
                }
                Action {
                    objectName: "vest.unlockMilestonesButton"
                    visible: !!root.selected && root.selected.kind === "milestone" && !!root.selected.mine.milestone_authority && !Logic.isClosed(root.selected) && Logic.hasLockedMilestone(root.selected)
                    look: root.look
                    label: "Unlock milestones"
                    onPressed: root.tab = "pay"
                }

                // Claim: read-only notice when no signer is active; otherwise destination + confirmation.
                SignerNeeded {
                    objectName: "vest.claimNeedsSigner"
                    visible: !!root.selected && Logic.receiveCategory(root.selected, root.pendingClaimState) === "claimable" && !root.hasSigner
                    action: "claim"
                }
                ColumnLayout {
                    visible: !!root.selected && root.hasSigner && Logic.receiveCategory(root.selected, root.pendingClaimState) === "claimable" && !Logic.hasPendingClaimForSchedule(root.selected, root.pendingClaimState) && (root.confirm === null || (!root.claimRequest && !root.walletPrivateJob && String(root.confirm.id) !== String(root.selected.id)))
                    Layout.fillWidth: true
                    Layout.topMargin: 8
                    spacing: 10
                    // One account per token: always show the token's claim-account status plainly
                    // (even with 1 account and no private account), and offer the one "Add <name>"
                    // step in wallet-folder mode when no holding exists yet.
                    Body {
                        objectName: "vest.receiverTokenStatusLine"
                        visible: root.isTokenSelected && root.receiverToken !== null && root.receiverToken.line !== ""
                        text: root.receiverToken ? root.receiverToken.line : ""
                        color: root.receiverToken && root.receiverToken.error
                            ? look.alarm
                            : (root.receiverToken && (root.receiverToken.needsAddToken || root.receiverToken.blockedByOther) ? look.ink : look.dim)
                        font.weight: root.receiverToken && (root.receiverToken.needsAddToken || root.receiverToken.blockedByOther || root.receiverToken.error) ? Font.Medium : Font.Normal
                    }
                    Link {
                        objectName: "vest.receiverTokenRetryLink"
                        look: root.look
                        visible: root.isTokenSelected && root.receiverToken !== null && root.receiverToken.error === true && !root.tokenHoldingsLoading && !(root.selectedDestPlan && root.selectedDestPlan.loading)
                        text: "Try again"
                        onPressed: root.retryReceiverToken()
                    }
                    Action {
                        objectName: "vest.receiverAddTokenButton"
                        visible: root.isTokenSelected && root.isWalletSigner() && root.receiverToken !== null && root.receiverToken.needsAddToken && root.addTokenSheet === null
                        look: root.look; strong: true; changes: true; busy: root.busy
                        label: root.receiverToken ? root.receiverToken.buttonLabel : "Add token"
                        busyLabel: "Working…"
                        onPressed: root.openAddToken("receive", root.selected ? Logic.base58Of(root.selected.token_base58 || root.selected.token) : "")
                    }
                    AddTokenSheet {
                        objectName: "vest.receiveAddTokenSheet"
                        visible: root.addTokenSheet !== null && root.addTokenSheet.source === "receive"
                    }
                    // Beneficiary slot taken (only on custom networks without ATA configured).
                    Body {
                        objectName: "vest.slotTakenLine"
                        visible: root.slotTakenText !== "" && !(root.isTokenSelected && root.receiverToken && root.receiverToken.blockedByOther)
                        text: root.slotTakenText
                        color: look.ink
                        font.weight: Font.Medium
                    }
                    Label { visible: root.destChoicesShown; text: "Where should this claim go?" }
                    Choice {
                        objectName: "vest.claimDestPublic"
                        visible: root.destChoicesShown
                        enabled: root.isTokenSelected ? !!(root.receiverToken && root.receiverToken.ready) : root.slotTakenText === ""
                        Layout.fillWidth: true
                        label: root.isTokenSelected ? ("Public · " + Logic.scheduleTokenName(root.selected) + " account") : "My public account"
                        detail: Logic.ownDestinationDetail(root.selected, root.effectiveSelectedHoldings, root.effectiveSelectedLoaded, root.publicTokenClaimBlocked, root.names, root.addedTokens, root.activeSigner, root.ataConfigured, root.walletSendJob, root.selectedDestAccountHint)
                        chosen: root.claimDest === "public" && !root.publicTokenClaimBlocked && (root.isTokenSelected ? !!(root.receiverToken && root.receiverToken.ready) : root.slotTakenText === "")
                        opacity: root.publicTokenClaimBlocked || (root.isTokenSelected ? !(root.receiverToken && root.receiverToken.ready) : root.slotTakenText !== "") ? 0.5 : 1
                        onPressed: if (!root.publicTokenClaimBlocked) root.claimDest = "public"
                    }
                    // 0.9.3: another of my shared public accounts, with what it can do with this token.
                    Label { visible: root.otherDestinations.length > 0; text: "Another of my accounts" }
                    Repeater {
                        model: root.otherDestinations
                        delegate: ColumnLayout {
                            id: otherDest
                            required property var modelData
                            required property int index
                            Layout.fillWidth: true
                            spacing: 4
                            Choice {
                                objectName: "vest.claimDestOther-" + otherDest.index
                                Layout.fillWidth: true
                                enabled: otherDest.modelData.usable
                                label: otherDest.modelData.label
                                detail: otherDest.modelData.detail
                                chosen: root.claimDest === otherDest.modelData.id
                                opacity: otherDest.modelData.usable ? 1 : 0.5
                                onPressed: if (otherDest.modelData.usable) root.claimDest = otherDest.modelData.id
                            }
                            Body {
                                visible: otherDest.modelData.why !== ""
                                Layout.leftMargin: 24
                                text: otherDest.modelData.why
                            }
                        }
                    }
                    Label { visible: root.privateReady && root.privateAccountList.length > 0 && root.otherDestinations.length > 0; text: "Privately" }
                    Repeater {
                        model: root.privateReady ? root.privateAccountList : []
                        delegate: Choice {
                            required property var modelData
                            required property int index
                            objectName: "vest.claimDestPrivate-" + index
                            Layout.fillWidth: true
                            label: "Private account · " + Logic.short(modelData.base58)
                            detail: "Private"
                            chosen: root.claimDest === Logic.privateAccountId(modelData)
                            onPressed: root.claimDest = Logic.privateAccountId(modelData)
                        }
                    }
                    Body {
                        text: Logic.destinationLine(root.claimDest, root.selected, String(Logic.privateProofMinutes(root.selected && !Logic.isNative(root.selected.token))), root.names)
                    }
                    Body {
                        objectName: "vest.sharePrivateLine"
                        visible: !root.isWalletSigner() && !root.privateReady && root.privateSupported
                        text: Logic.sharePrivateLine(root.publicAccounts.length, Logic.shareHint(wallet.accounts, [root.selected ? Logic.base58Of(root.selected.beneficiary) : ""]))
                    }
                    Action {
                        objectName: "vest.sharePrivateButton"
                        visible: !root.isWalletSigner() && !root.privateReady && root.privateSupported
                        look: root.look; changes: true; busy: root.busy
                        label: "Share a private account"
                        busyLabel: "Working…"; working: root.sharingPrivate
                        onPressed: root.sharePrivateAccount()
                    }
                    Body {
                        visible: !root.isWalletSigner() && !root.privateSupported
                        text: "To claim privately, update Names Wallet to a version that supports private claims."
                    }
                    Body {
                        objectName: "vest.tokenClaimNeedsNamesUpdate"
                        visible: !root.isWalletSigner() && root.publicTokenClaimBlocked
                        color: look.alarm
                        text: Logic.TOKEN_PUBLIC_CLAIM_BLOCKED
                    }
                    Action {
                        id: checkClaimAction
                        objectName: "vest.checkClaimButton"
                        look: root.look; strong: true; changes: true; busy: root.busy
                        notifyBlocked: root.pendingSendBlocked
                        enabledNow: root.claimDestUsable
                        enabled: root.claimDestUsable
                        label: "Check claim"; busyLabel: "Checking…"; working: root.workingOn === "summary"
                        onPressed: root.claimDest === "public" || root.claimDest.indexOf("Public/") === 0 ? root.beginClaim() : root.beginPrivateClaim(root.claimDest)
                        onBlockedPressed: root.showBlockedReason("claim", root.selected ? String(root.selected.id) : "")
                    }
                    Body {
                        // Vest 0.11.5: a grey Check claim says why at once, as Create does on Paying out.
                        objectName: "vest.claimPendingSendNote"
                        visible: root.pendingSendBlocked && !checkClaimAction.live
                            && Logic.schedulePendingSendNote(root.selected, root.walletSendJob, root.walletPrivateJob) === ""
                            // hidden only while the red line below says it for this same schedule
                            && !(root.resultAt === "claim" && root.selected !== null && (root.resultFor === "" || String(root.selected.id) === root.resultFor)
                                 && root.resultLine === root.pendingSendRefusalText)
                        text: root.pendingSendRefusalText
                        color: look.dim
                    }
                    Body {
                        objectName: "vest.schedulePendingSendNote"
                        readonly property string note: Logic.schedulePendingSendNote(root.selected, root.walletSendJob, root.walletPrivateJob)
                        visible: note !== ""
                        text: note
                        color: look.ink
                        font.weight: Font.Medium
                    }
                    Body {
                        objectName: "vest.checkClaimWaitLine"
                        visible: root.workingOn === "summary" && root.claimCheckStartedAt > 0
                        text: Logic.checkClaimWaitLine(root.claimCheckStartedAt, root.tick, root.claimCheckLabel)
                        color: look.dim
                    }
                }
                // Vest 0.11.5: while a claim of another schedule is open, this one's claim part is hidden; say why.
                Body {
                    objectName: "vest.claimWaitsForOtherNote"
                    visible: !!root.selected && root.hasSigner && root.confirm !== null && (!!root.claimRequest || !!root.walletPrivateJob)
                        && String(root.confirm.id) !== String(root.selected.id) && root.pendingSendRefusalText !== ""
                        && Logic.receiveCategory(root.selected, root.pendingClaimState) === "claimable" && !Logic.hasPendingClaimForSchedule(root.selected, root.pendingClaimState)
                    text: root.pendingSendRefusalText
                    color: look.dim
                }

                // Vest 0.10.3: the holding set-up has landed; the claim card follows.
                Body {
                    objectName: "vest.setupDoneLine"
                    visible: root.setupDone !== null && root.confirm !== null && !root.confirm.needsHolding && !root.confirm.setupJustDone
                        && !!root.selected && String(root.confirm.id) === String(root.selected.id) && root.setupDone.id === String(root.confirm.id)
                    text: root.setupDone ? root.setupDone.line : ""
                    color: look.ink
                    font.weight: Font.Medium
                }
                Sheet {
                    id: claimSheet
                    // Vt1 item 3: only under the schedule it is for.
                    visible: root.confirm !== null && !!root.selected && String(root.confirm.id) === String(root.selected.id)
                    readonly property var sheetActions: Logic.ataSetupSheetActionState(root.confirm, root.walletSendJob, root.walletPrivateJob, root.claimRequest)
                    readonly property var feeNotes: root.confirm && root.confirm.isPrivate && root.confirm.checkResult
                        ? Logic.privateFeeNotes(root.confirm.checkResult, {
                            isToken: root.confirm.isToken,
                            claimAmount: root.confirm.amount,
                            payer: root.confirm.signerHex || root.confirm.signer,
                            names: root.names,
                            decimals: root.nativeDecimals
                          })
                        : null
                    Heading { text: Logic.claimSheetHeading(root.confirm) }
                    Body {
                        objectName: "vest.holdingSetupLine"
                        visible: !!(root.confirm && root.confirm.needsHolding)
                        text: root.confirm && root.confirm.needsHolding ? root.confirm.offer.line : ""
                        color: look.ink
                    }
                    // Fixed token account (ATA) set-up sheet details: token id, fixed address, fee + Copy links.
                    FactRow {
                        objectName: "vest.ataSetupTokenRow"
                        visible: !!(root.confirm && root.confirm.needsAtaSetup)
                        look: root.look; key: "Token ID"; monospace: true
                        value: root.confirm && root.confirm.needsAtaSetup && root.confirm.offer ? root.confirm.offer.tokenLine : ""
                    }
                    FactRow {
                        objectName: "vest.ataSetupAddressRow"
                        visible: !!(root.confirm && root.confirm.needsAtaSetup && root.confirm.ataAccount)
                        look: root.look; key: "Fixed address"; monospace: true
                        value: root.confirm && root.confirm.needsAtaSetup ? (root.confirm.ataAccount || "") : ""
                    }
                    Flow {
                        visible: !!(root.confirm && root.confirm.needsAtaSetup)
                        Layout.fillWidth: true
                        spacing: 12
                        Link {
                            objectName: "vest.ataSetupCopyToken"
                            look: root.look
                            visible: !!(root.confirm && root.confirm.tokenBase58)
                            text: Logic.copyLinkText("Copy token id", "Token id", root.copiedKey === "ataTok:" + (root.confirm ? root.confirm.tokenBase58 : ""))
                            onPressed: root.copy(root.confirm ? root.confirm.tokenBase58 : "", "ataTok:" + (root.confirm ? root.confirm.tokenBase58 : ""))
                        }
                        Link {
                            objectName: "vest.ataSetupCopyAddress"
                            look: root.look
                            visible: !!(root.confirm && root.confirm.ataAccount)
                            text: Logic.copyLinkText("Copy fixed address", "Fixed address", root.copiedKey === "ataAddr:" + (root.confirm ? root.confirm.ataAccount : ""))
                            onPressed: root.copy(root.confirm ? root.confirm.ataAccount : "", "ataAddr:" + (root.confirm ? root.confirm.ataAccount : ""))
                        }
                    }
                    Body {
                        objectName: "vest.ataSetupFallbackLine"
                        visible: !!(root.confirm && root.confirm.needsAtaSetup && root.confirm.ataFallback)
                        color: look.ink
                        font.weight: Font.Medium
                        text: root.confirm && root.confirm.ataFallback ? root.confirm.ataFallback : ""
                    }
                    Body {
                        objectName: "vest.ataSetupAlreadyPendingLine"
                        visible: !!(root.confirm && root.confirm.pendingAlreadyLine)
                        color: look.ink
                        font.weight: Font.Medium
                        text: root.confirm && root.confirm.pendingAlreadyLine ? root.confirm.pendingAlreadyLine : ""
                    }
                    WalletSendStatus {
                        visible: !!(root.confirm && root.confirm.needsAtaSetup && root.walletSendJob !== null && root.walletSendJob.kind === "add_token")
                        job: root.walletSendJob
                        lineObjectName: "vest.ataSetupWalletProgress"
                    }
                    Body {
                        objectName: "vest.claimDriftNote"
                        visible: !!(root.confirm && root.confirm.vestsOverTime)
                        text: root.confirm && root.confirm.walletSigner
                            ? "This is the amount now. It grows every minute, so the settled claim may be slightly more."
                            : "This is the amount now. It grows every minute, so Names Wallet may show slightly more."
                    }
                    FactRow {
                        objectName: "vest.claimSheetReceives"
                        visible: !(root.confirm && root.confirm.needsAtaSetup)
                        look: root.look; key: "Receives"
                        value: Logic.claimSheetReceivesValue(root.confirm, root.names)
                    }
                    FactRow {
                        look: root.look; key: "Signs and pays the fee"
                        visible: !!(root.confirm && (root.confirm.isPrivate || (!root.confirm.needsHolding && (root.confirm.to || Logic.claimResultToLabel(root.confirm, root.names) !== "")) || root.confirm.walletSigner))
                        value: root.confirm && root.confirm.isPrivate ? Logic.labelled(root.confirm.signerHex || root.confirm.signer, root.names)
                            : root.confirm && root.confirm.feePayer ? Logic.labelled(root.confirm.feePayer, root.names) : ""
                    }
                    FactRow {
                        look: root.look; key: "Network fee"
                        value: root.confirm && (root.confirm.isPrivate || root.confirm.walletSigner || root.confirm.feeText)
                            ? (root.confirm.feeText || "Working out the fee…")
                            : root.confirm ? Logic.publicFeeLine(Logic.labelled(root.confirm.feePayer || root.confirm.destAccount, root.names)) : ""
                    }
                    // 0.9.3: Names Wallet lets the person pick the signing account, so say which one.
                    Body {
                        objectName: "vest.approveAsLine"
                        visible: Logic.approveAsLine(root.confirm, root.names) !== ""
                        text: Logic.approveAsLine(root.confirm, root.names)
                        color: look.ink
                    }
                    // R5-8: the private fee step can take minutes: how long so far, and why.
                    Body {
                        objectName: "vest.privateFeeWait"
                        visible: !!(root.confirm && root.confirm.isPrivate && !root.confirm.walletSigner && root.confirm.checkingFee)
                        text: root.confirm && root.confirm.isPrivate ? Logic.privateFeeWaitLine(root.confirm.checkStartedAt, root.tick) : ""
                    }
                    Body {
                        objectName: "vest.feeCheckLine"
                        // Private fee check, wallet-folder fee check, Names-mode public fee check when known, and any refusal.
                        visible: !!(root.confirm && root.confirm.fee.message !== "" && (root.confirm.isPrivate || !root.confirm.fee.ok || !root.confirm.needsHolding))
                        text: root.confirm ? root.confirm.fee.message : ""
                        color: root.confirm && (!root.confirm.fee.ok || root.confirm.fee.alarm) && !root.confirm.checkingFee ? look.alarm : look.dim
                    }
                    Body {
                        objectName: "vest.privateFeeLeaves"
                        visible: !!(claimSheet.feeNotes && claimSheet.feeNotes.leaves !== "")
                        text: claimSheet.feeNotes ? claimSheet.feeNotes.leaves : ""
                    }
                    Body {
                        objectName: "vest.privateFeeExplain"
                        visible: !!(claimSheet.feeNotes && claimSheet.feeNotes.explain !== "")
                        text: claimSheet.feeNotes ? claimSheet.feeNotes.explain : ""
                    }
                    Body {
                        objectName: "vest.privateFeeCheaperPublic"
                        visible: !!(claimSheet.feeNotes && claimSheet.feeNotes.smaller !== "")
                        text: claimSheet.feeNotes ? claimSheet.feeNotes.smaller : ""
                        color: look.ink
                        font.weight: Font.Medium
                    }
                    // Item 5: the privacy disclosure in paragraphs (it read as one dense run at 390 px).
                    ColumnLayout {
                        id: disclosureBlock
                        objectName: "vest.privacyDisclosure"
                        visible: !!(root.confirm && root.confirm.isPrivate && root.confirm.disclosure !== "")
                        readonly property var parts: Logic.disclosureParts(root.confirm && root.confirm.isPrivate ? root.confirm.disclosure : "")
                        Layout.fillWidth: true
                        spacing: 8
                        Body { text: disclosureBlock.parts.title; color: look.ink; font.weight: Font.DemiBold }
                        Repeater {
                            model: disclosureBlock.parts.paragraphs
                            delegate: Body {
                                required property var modelData
                                text: modelData
                                color: look.ink
                            }
                        }
                    }
                    Body {
                        visible: !!(root.confirm && root.confirm.isPrivate && !root.walletPrivateJob)
                        text: root.confirm && root.confirm.isPrivate
                            ? (root.confirm.walletSigner
                                ? Logic.WALLET_PROVING_BASE
                                : "Proving runs on this computer and usually takes about " + Logic.privateProofMinutes(root.confirm.isToken) + " minutes on a recent Mac. You can keep using Basecamp while it runs.")
                            : ""
                    }
                    Body {
                        objectName: "vest.walletProvingLine"
                        visible: root.walletPrivateJob !== null && root.confirm !== null && String(root.confirm.id) === root.walletPrivateJob.scheduleId
                        text: root.walletPrivateJob !== null
                            ? (root.walletPrivateJob.txHash
                                ? Logic.walletSendingLine(root.walletPrivateJob.startedAt, root.tick, root.walletPrivateJob.pollNote, "", root.walletPrivateJob.txHash, root.walletPrivateJob.includedBlock, root.walletPrivateJob.confirmations, root.walletPrivateJob.finalityDepth, root.currentScanTip)
                                : Logic.walletProvingLine(root.walletPrivateJob.startedAt, root.tick, root.walletPrivateJob.pollNote))
                            : ""
                        color: look.ink
                        font.weight: Font.Medium
                    }
                    Link {
                        look: root.look
                        visible: !!(root.walletPrivateJob && root.walletPrivateJob.txHash && root.confirm !== null && String(root.confirm.id) === root.walletPrivateJob.scheduleId)
                        text: Logic.copyLinkText("Copy transaction id", "Transaction id", root.copiedKey === "privTx:" + (root.walletPrivateJob ? root.walletPrivateJob.txHash : ""))
                        onPressed: root.copy(root.walletPrivateJob ? root.walletPrivateJob.txHash : "", "privTx:" + (root.walletPrivateJob ? root.walletPrivateJob.txHash : ""))
                    }
                    Link {
                        objectName: "vest.walletPrivateStopWaitingLink"
                        look: root.look
                        visible: root.walletPrivateJob !== null && root.confirm !== null && String(root.confirm.id) === root.walletPrivateJob.scheduleId && Logic.canStopWaiting(root.walletPrivateJob, root.tick)
                        text: "Stop waiting here"
                        onPressed: root.detachCurrentSend(root.walletPrivateJob)
                    }
                    Body {
                        objectName: "vest.walletPrivateStopWaitingNote"
                        visible: root.walletPrivateJob !== null && root.confirm !== null && String(root.confirm.id) === root.walletPrivateJob.scheduleId && Logic.canStopWaiting(root.walletPrivateJob, root.tick)
                        text: Logic.STOP_WAITING_NOTE
                        color: look.dim
                    }
                    WalletSendStatus {
                        visible: root.walletSendJob !== null && root.walletSendJob.kind === "claim" && root.confirm !== null && String(root.confirm.id) === root.walletSendJob.scheduleId
                        job: root.walletSendJob
                        lineObjectName: "vest.walletClaimSendingLine"
                    }
                    Body {
                        objectName: "vest.proverDownloadNote"
                        visible: !!(root.confirm && root.confirm.isPrivate && root.confirm.needsProver)
                        text: "Names Wallet needs a one-time download to prove private claims on this computer; approve it in Names Wallet."
                        color: look.ink
                    }
                    Action {
                        objectName: "vest.openNamesForProverButton"
                        visible: !!(root.confirm && root.confirm.isPrivate && root.confirm.needsProver)
                        look: root.look
                        label: "Open Names Wallet"
                        busyLabel: "Opening Names Wallet…"
                        working: root.openingNames
                        onPressed: root.openNamesWallet()
                    }
                    Body {
                        objectName: "vest.claimStatusLine"
                        visible: root.claimRequest !== null && !(root.confirm && root.confirm.isPrivate && (root.confirm.needsProver || root.confirm.checkingFee))
                        text: root.confirm && root.confirm.isPrivate
                            ? Logic.privatePhaseLine(root.claimRequest, root.tick, root.confirm.isToken)
                            : Logic.requestLine(root.claimRequest, root.confirm && root.confirm.needsHolding ? "the holding set-up" : "the claim")
                        color: look.ink
                    }
                    Link {
                        objectName: "vest.claimStatusCopyTx"
                        look: root.look
                        visible: root.claimRequest !== null && Logic.requestTx(root.claimRequest) !== "" && !(root.confirm && root.confirm.isPrivate && (root.confirm.needsProver || root.confirm.checkingFee))
                        text: Logic.copyLinkText("Copy transaction id", "Transaction id", root.copiedKey === "claimReqTx:" + Logic.requestTx(root.claimRequest))
                        onPressed: root.copy(Logic.requestTx(root.claimRequest), "claimReqTx:" + Logic.requestTx(root.claimRequest))
                    }
                    Flow {
                        Layout.fillWidth: true
                        spacing: 8
                        Action {
                            objectName: "vest.setupHoldingButton"
                            visible: claimSheet.sheetActions.showSetupButton
                            look: root.look; strong: true; changes: true; busy: root.busy
                            enabledNow: Logic.setupHoldingButtonEnabled(root.confirm, root.walletSendJob)
                            enabled: Logic.setupHoldingButtonEnabled(root.confirm, root.walletSendJob)
                            label: root.confirm && root.confirm.needsHolding ? (root.confirm.offer.buttonLabel || root.confirm.offer.button || "") : ""
                            busyLabel: "Working…"
                            working: root.workingOn === "setup" || (root.walletSendJob !== null && root.walletSendJob.kind === "add_token")
                            onPressed: root.setupHolding()
                        }
                        Action {
                            objectName: "vest.confirmClaimButton"
                            visible: claimSheet.sheetActions.showConfirmClaimButton
                            look: root.look; strong: true; changes: true; busy: root.busy
                            enabledNow: Logic.confirmClaimButtonEnabled(root.confirm, root.walletSendJob, root.walletPrivateJob, root.claimRequest)
                            enabled: Logic.confirmClaimButtonEnabled(root.confirm, root.walletSendJob, root.walletPrivateJob, root.claimRequest)
                            label: root.confirm && root.confirm.walletSigner
                                ? (root.confirm.isPrivate ? "Claim privately" : "Claim")
                                : (root.width < 480 && !(root.confirm && root.confirm.isPrivate) ? "Claim" : (root.confirm && root.confirm.isPrivate ? "Claim privately" : "Claim in Names Wallet"))
                            busyLabel: root.confirm && root.confirm.walletSigner
                                ? (root.confirm.isPrivate ? Logic.walletPrivateClaimBusyLabel(root.walletPrivateJob) : (root.walletSendJob !== null ? "Sending…" : "Claiming…"))
                                : (root.confirm && root.confirm.isPrivate ? Logic.privateBusyLabel(root.claimRequest) : (root.claimRequest !== null && Logic.isSentWaiting(root.claimRequest) ? "Sent" : "Waiting for Names…"))
                            working: root.workingOn === "claim" || root.walletPrivateJob !== null || (root.walletSendJob !== null && root.walletSendJob.kind === "claim") || !!(root.confirm && !root.confirm.walletSigner && root.confirm.isPrivate && (root.confirm.checkingFee || (root.claimRequest !== null && (root.claimRequest.state === "running" || root.claimRequest.state === "sent"))))
                            onPressed: root.confirm && root.confirm.isPrivate ? root.openPrivateClaim() : root.confirmClaim()
                        }
                        Action {
                            objectName: "vest.recheckPrivateClaimButton"
                            visible: !!(root.confirm && root.confirm.isPrivate && !root.confirm.checkingFee && !root.confirm.fee.ok && root.claimRequest === null && root.walletPrivateJob === null)
                            look: root.look; changes: true; busy: root.busy
                            label: "Check claim again"; busyLabel: "Checking…"; working: root.workingOn === "summary"
                            onPressed: root.beginPrivateClaim(root.confirm.destAccount)
                        }
                        Action {
                            objectName: "vest.closePendingClaimSheetButton"
                            look: root.look
                            label: "Close"
                            visible: claimSheet.sheetActions.showCloseButton
                            onPressed: root.closePendingSheet()
                        }
                        Action {
                            objectName: "vest.cancelClaimButton"
                            look: root.look
                            label: "Don't claim"
                            visible: claimSheet.sheetActions.showDontClaimButton && root.walletPrivateJob === null && Logic.claimCancelShown(root.workingOn, root.claimRequest)
                            onPressed: root.cancelClaim()
                        }
                        Link {
                            objectName: "vest.withdrawClaimLink"
                            look: root.look; height: 38; verticalAlignment: Text.AlignVCenter
                            visible: !(root.confirm && root.confirm.walletSigner) && Logic.claimWithdrawShown(root.workingOn, root.claimRequest, !!(root.confirm && root.confirm.isPrivate))
                            text: "Withdraw the request"
                            onPressed: root.withdrawClaim()
                        }
                    }
                }
                ResultLines { id: claimResultLines; objectName: "vest.claimResult"; active: root.resultAt === "claim" && root.receiving && root.selected !== null && (root.resultFor === "" || String(root.selected.id) === root.resultFor) }
            }

            Card {
                visible: root.receiving && (root.canWrite || !root.hasSigner) && root.selected !== null && root.selected.transferable && !Logic.isClosed(root.selected)
                Heading { text: "Hand this schedule to someone else" }
                Body { text: "This schedule was made transferable: what is still locked can go to another account." }
                SignerNeeded {
                    objectName: "vest.transferNeedsSigner"
                    visible: !root.hasSigner
                    action: "transfer"
                }
                ColumnLayout {
                    visible: root.hasSigner && root.canWrite
                    Layout.fillWidth: true
                    spacing: 10
                    Label { text: "Who receives it" }
                    Field {
                        id: transferField; objectName: "vest.transferField"; look: root.look; Layout.fillWidth: true; hint: "Address or LNS name"
                        onTextChanged: { root.transferTo = null; transferTimer.restart() }
                        onAccepted: { transferTimer.stop(); root.checkTransferTo("done") }
                        onEditingFinished: { transferTimer.stop(); root.checkTransferTo("done") }
                    }
                    Text {
                        objectName: "vest.transferToLine"
                        textFormat: Text.PlainText
                        visible: root.transferTo !== null
                        Layout.fillWidth: true
                        text: root.transferTo ? root.transferTo.text : ""
                        color: !root.transferTo || root.transferTo.checking || (root.isWalletSigner() && root.transferTo.proceed) ? look.dim : root.transferTo.ok ? look.ink : look.alarm
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        font.weight: root.transferTo && root.transferTo.ok ? Font.DemiBold : Font.Normal
                        wrapMode: Text.Wrap
                    }
                    Action {
                        objectName: "vest.transferButton"
                        visible: root.walletTransferSheet === null && !(root.walletSendJob !== null && root.walletSendJob.kind === "transfer" && !!root.selected && String(root.selected.id) === root.walletSendJob.scheduleId)
                        look: root.look; changes: true; busy: root.busy
                        notifyBlocked: root.pendingSendBlocked
                        label: "Transfer schedule"; busyLabel: root.walletSendJob !== null && root.walletSendJob.kind === "transfer" ? "Sending…" : "Transferring…"; working: root.workingOn === "transfer"
                        onPressed: root.doTransfer(root.selected.id, transferField.text)
                        onBlockedPressed: root.showBlockedReason("transfer", root.selected ? String(root.selected.id) : "")
                    }
                    WalletSendStatus {
                        visible: root.walletSendJob !== null && root.walletSendJob.kind === "transfer" && !!root.selected && String(root.selected.id) === root.walletSendJob.scheduleId
                        job: root.walletSendJob
                        lineObjectName: "vest.walletTransferSendingLine"
                    }
                    Body {
                        objectName: "vest.transferPendingSendNote"
                        readonly property string note: (root.walletSendJob !== null && !(root.walletSendJob.kind === "transfer" && !!root.selected && String(root.selected.id) === root.walletSendJob.scheduleId)) || root.walletPrivateJob !== null
                            ? Logic.schedulePendingSendNote(root.selected, root.walletSendJob, root.walletPrivateJob) : ""
                        visible: note !== ""
                        text: note
                        color: look.ink
                        font.weight: Font.Medium
                    }
                    Sheet {
                        objectName: "vest.walletTransferSheet"
                        visible: root.walletTransferSheet !== null && !!root.selected && String(root.walletTransferSheet.id) === String(root.selected.id)
                        Heading { text: root.walletTransferSheet ? root.walletTransferSheet.sheet.title : "" }
                        Body { text: root.walletTransferSheet ? root.walletTransferSheet.sheet.what : ""; color: look.ink }
                        FactRow { look: root.look; key: "From account"; value: root.walletTransferSheet ? root.walletTransferSheet.sheet.from : "" }
                        Flow {
                            Layout.fillWidth: true
                            spacing: 8
                            Action {
                                objectName: "vest.confirmWalletTransferButton"
                                look: root.look; strong: true; grave: true; changes: true; busy: root.busy
                                label: root.walletTransferSheet ? root.walletTransferSheet.sheet.button : "Confirm transfer"
                                busyLabel: "Transferring…"
                                working: root.workingOn === "transfer"
                                onPressed: root.confirmWalletTransfer()
                            }
                            Action {
                                objectName: "vest.cancelWalletTransferButton"
                                look: root.look
                                label: "Cancel"
                                onPressed: root.walletTransferSheet = null
                            }
                        }
                    }
                }
                ResultLines { id: transferResultLines; objectName: "vest.transferResult"; active: root.resultAt === "transfer" && root.receiving && root.canWrite && root.selected !== null && root.selected.transferable && !Logic.isClosed(root.selected) && (root.resultFor === "" || String(root.selected.id) === root.resultFor) }
            }

            TechDetails {
                visible: root.receiving && root.selected !== null
                look: root.look
                summary: root.selected ? Logic.scheduleHeading(root.selected) : ""
                FactRow { look: root.look; visible: root.selected !== null && Logic.scheduleNumber(root.selected) !== ""; key: "Schedule number"; value: root.selected ? String(Logic.scheduleNumber(root.selected)) : ""; monospace: true }
                FactRow { look: root.look; key: "Schedule code"; value: root.selected && root.selected.address ? Logic.base58Of(root.selected.address) : ""; monospace: true }
                FactRow { look: root.look; key: "Receives"; value: root.selected ? root.selected.beneficiary : ""; monospace: true }
                FactRow { look: root.look; key: "Creator"; value: root.selected ? root.selected.creator : ""; monospace: true }
                FactRow {
                    look: root.look; key: "Token"
                    value: root.selected
                        ? (Logic.isNative(root.selected.token)
                            ? "LEZ"
                            : (root.selected.token_name && String(root.selected.token_name).trim().toUpperCase() !== Logic.TOKEN
                                ? Logic.clean(root.selected.token_name) + " · " + Logic.base58Of(root.selected.token)
                                : Logic.base58Of(root.selected.token)))
                        : ""
                    monospace: !!(root.selected && !Logic.isNative(root.selected.token))
                }
                FactRow { look: root.look; key: "Amounts (base units)"; value: root.selected ? "total " + root.selected.total + " · claimed " + root.selected.claimed + " · claimable " + root.selected.claimable : ""; monospace: true }
                FactRow { look: root.look; visible: !!(root.selected && root.lastTx !== "" && root.lastTxFor === String(root.selected.id)); key: "Last transaction"; value: root.lastTx; monospace: true }
                FactRow { look: root.look; key: "Network time"; value: Logic.dateText(root.viewTime()) + " (" + root.viewTime() + " ms)" }
            }

            // ── Pay out ─────────────────────────────────────────────────────────────

            Card {
                visible: root.tab === "pay" && !root.hasSigner && root.chainOpen
                Heading { text: "New schedule" }
                Body { text: "Lock LEZ or a token for someone and let it unlock over time." }
                SignerNeeded { objectName: "vest.createNeedsSigner"; action: "create" }
            }

            Card {
                visible: root.tab === "pay" && !root.canWrite && root.activeSigner === "names"
                Heading { text: "Paying out with Names Wallet: not yet" }
                Body { text: Logic.NAMES_CANT_PAY }
            }

            Card {
                visible: root.tab === "pay" && root.connected
                Heading { text: "New schedule" }
                Body { text: "Lock LEZ or a token for someone and let it unlock over time. Example: 1,000 LEZ, nothing for a year, then unlocking evenly over the next three years." }
                Label { text: "What to pay" }
                Body {
                    objectName: "vest.tokenNeedsNamesUpdate"
                    visible: !root.isWalletSigner() && root.namesCanCall && !root.namesReachesTokens
                    color: root.isTokenCreate ? look.alarm : look.dim
                    text: Logic.TOKEN_NAMES_UPDATE
                }
                Choice {
                    objectName: "vest.assetLez"
                    Layout.fillWidth: true
                    label: "LEZ"
                    detail: {
                        var payer = findById(root.publicAccounts, root.cCreator)
                        return payer ? Logic.balanceText(payer, root.balanceFailed, root.nativeDecimals) : ""
                    }
                    chosen: root.cAssetMode === "lez"
                    onPressed: { root.cAssetMode = "lez"; root.cTokenDef = "" }
                }
                Repeater {
                    model: root.payTokens
                    delegate: Choice {
                        required property var modelData
                        required property int index
                        objectName: "vest.assetHolding-" + index
                        Layout.fillWidth: true
                        label: Logic.holdingLabel(modelData)
                        detail: Logic.payTokenChoiceDetail(modelData)
                        chosen: root.cAssetMode === "holding" && root.cTokenDef === modelData.definition
                        onPressed: { root.cAssetMode = "holding"; root.cTokenDef = modelData.definition }
                    }
                }
                Choice {
                    objectName: "vest.assetCustom"
                    Layout.fillWidth: true
                    label: "Another token by its definition address"
                    detail: ""
                    chosen: root.cAssetMode === "custom"
                    onPressed: { root.cAssetMode = "custom"; root.cTokenDef = "" }
                }
                RowLayout {
                    visible: root.addTokenSheet === null
                    Layout.fillWidth: true
                    spacing: 12
                    Action {
                        objectName: "vest.payAddTokenButton"
                        look: root.look; changes: true; busy: root.busy
                        label: "Add token"
                        onPressed: root.openAddToken("pay", "")
                    }
                    // Beside the button, which is taller: it comes and goes without moving the form.
                    Body {
                        objectName: "vest.tokenHoldingsStatus"
                        opacity: root.tokenHoldingsLoading ? 1 : 0
                        Layout.preferredHeight: 38
                        Layout.alignment: Qt.AlignVCenter
                        verticalAlignment: Text.AlignVCenter
                        lineHeight: 1
                        maximumLineCount: 2
                        elide: Text.ElideRight
                        font.pixelSize: look.px(12)
                        text: Logic.tokenHoldingsStatusLine(root.tokenHoldingsLoading, root.tokenHoldingsLoaded, root.tokenHoldingsError)
                    }
                }
                AddTokenSheet {
                    objectName: "vest.payAddTokenSheet"
                    visible: root.addTokenSheet !== null && root.addTokenSheet.source === "pay"
                }
                // Paying out a token: show its own account + LEZ create-fee check / Names receive-address line (never an account picker).
                Body {
                    objectName: "vest.payTokenStatusLine"
                    visible: root.isTokenCreate && root.payTokenStatus !== null && root.payTokenStatus.line !== ""
                    color: root.payTokenStatus && !root.payTokenStatus.ok && !root.payTokenStatus.checking ? look.alarm : look.dim
                    text: root.payTokenStatus ? root.payTokenStatus.line : ""
                }
                Action {
                    objectName: "vest.paySetupSelectedTokenButton"
                    visible: root.isTokenCreate && root.isWalletSigner() && root.payTokenStatus !== null && root.payTokenStatus.needsAddToken && root.selectedPayToken !== null && root.addTokenSheet === null
                    look: root.look; strong: true; changes: true; busy: root.busy
                    label: root.selectedPayToken ? ("Add " + (Logic.tokenNameOf(root.selectedPayToken) || Logic.short(root.selectedPayToken.definition))) : "Add token"
                    onPressed: if (root.selectedPayToken) root.openAddToken("pay", root.selectedPayToken.definition)
                }
                Body {
                    objectName: "vest.tokenHoldingsError"
                    visible: root.payHoldingsError !== ""
                    color: look.alarm
                    font.pixelSize: look.px(14)
                    text: Logic.tokenHoldingsStatusLine(false, true, root.payHoldingsError)
                }
                Action {
                    objectName: "vest.refreshTokensButton"
                    visible: root.payHoldingsError !== ""
                    look: root.look
                    label: "Check tokens again"
                    busyLabel: "Working…"
                    working: root.tokenHoldingsLoading
                    onPressed: root.readTokenHoldings()
                }
                ColumnLayout {
                    visible: root.cAssetMode === "custom"
                    Layout.fillWidth: true
                    spacing: 4
                    Label { text: "Token definition address" }
                    Field {
                        id: customTokenField
                        objectName: "vest.customTokenField"
                        look: root.look
                        Layout.fillWidth: true
                        code: true
                        hint: "Paste the token's definition address"
                        onTextChanged: { root.clearCreateError(); root.customTokenCheck = null; tokenCheckTimer.restart() }
                    }
                    Body {
                        objectName: "vest.customTokenCheckLine"
                        visible: root.customTokenCheck !== null && (root.customTokenCheck.checking || root.customTokenCheck.error !== "" || root.customTokenCheck.name !== "")
                        color: root.customTokenCheck !== null && root.customTokenCheck.error !== "" ? look.alarm : look.dim
                        text: Logic.tokenCheckLine(root.customTokenCheck)
                    }
                    Text {
                        objectName: "vest.customTokenCanonicalNote"
                        textFormat: Text.PlainText
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        visible: customTokenField.text.trim() === ""
                        text: "Must be a token made with the network's token program."
                        color: look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                    }
                    Text {
                        objectName: "vest.customTokenHint"
                        textFormat: Text.PlainText
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        visible: customTokenField.text.trim() !== "" && text !== ""
                        text: Logic.customTokenStatus(customTokenField.text, root.tokenHoldings, root.tokenHoldingsLoaded, root.customTokenCheck)
                        color: Logic.tokenAddressProblem(customTokenField.text) !== "" ? look.alarm : look.dim
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                    }
                }
                // "Paid from": account picker for LEZ; plain read-only line for tokens (never a choice).
                Label { text: "Paid from" }
                Body {
                    objectName: "vest.payFromTokenLine"
                    visible: root.isTokenCreate
                    color: look.ink
                    text: Logic.paidFromTokenLine(root.tokenPayerAccount, root.selectedPayToken, root.activeSigner, root.names, root.nativeDecimals, root.tokenHoldingsLoaded)
                }
                Body { visible: !root.isTokenCreate && root.publicAccounts.length === 0; text: "Your wallet has no public account to pay from." }
                Repeater {
                    model: !root.isTokenCreate ? root.publicAccounts : []
                    delegate: Choice {
                        required property var modelData
                        required property int index
                        objectName: "vest.payFrom-" + index
                        Layout.fillWidth: true
                        label: modelData.name ? modelData.name + " · " + Logic.short(modelData.base58) : Logic.short(modelData.base58)
                        detail: Logic.balanceText(modelData, root.balanceFailed, root.nativeDecimals)
                        chosen: root.cCreator === modelData.id
                        onPressed: root.selectCreator(modelData.id)
                    }
                }
                Body {
                    objectName: "vest.noFundsHint"
                    visible: !root.isTokenCreate && root.publicAccounts.length > 0 && root.publicAccounts.every(function(a) { return String(a.balance) === "0" })
                    text: root.isWalletSigner()
                        ? "Your accounts hold no LEZ yet. Fund the paying account first; Create stops until it holds enough."
                        : "Your accounts hold no LEZ yet. Add LEZ to the paying account in Names Wallet first; Create stops until it holds enough."
                }
                Label { text: "How it unlocks" }
                Flow {
                    Layout.fillWidth: true
                    spacing: 8
                    ChoiceInline { objectName: "vest.kindLinear"; label: "Evenly"; chosen: root.cKind === "linear"; onPressed: root.cKind = "linear" }
                    ChoiceInline { objectName: "vest.kindCliff"; label: "Cliff, then evenly"; chosen: root.cKind === "cliff-linear"; onPressed: root.cKind = "cliff-linear" }
                    ChoiceInline { objectName: "vest.kindMilestone"; label: "Milestones"; chosen: root.cKind === "milestone"; onPressed: root.cKind = "milestone" }
                }
                Timeline { kind: root.cKind }
                Body { text: Logic.kindExplain(root.cKind) }
                GridLayout {
                    id: dateFields
                    visible: root.cKind !== "milestone"
                    Layout.fillWidth: true
                    columns: width >= (root.cKind === "cliff-linear" ? 520 : 350) ? (root.cKind === "cliff-linear" ? 3 : 2) : 1
                    columnSpacing: 10
                    rowSpacing: 8
                    ColumnLayout {
                        Layout.fillWidth: true
                        Layout.preferredWidth: 1
                        Layout.alignment: Qt.AlignTop
                        spacing: 4
                        Label { text: "Starts" }
                        DateTimeField { id: startField; objectName: "vest.startField"; look: root.look; room: dateFields.width; Layout.fillWidth: true; hint: "Pick a date"; onMsChanged: root.clearCreateError() }
                    }
                    ColumnLayout {
                        visible: root.cKind === "cliff-linear"
                        Layout.fillWidth: true
                        Layout.preferredWidth: 1
                        Layout.alignment: Qt.AlignTop
                        spacing: 4
                        Label { text: "Cliff" }
                        DateTimeField { id: cliffField; objectName: "vest.cliffField"; look: root.look; room: dateFields.width; Layout.fillWidth: true; hint: "Pick a date"; onMsChanged: root.clearCreateError() }
                    }
                    ColumnLayout {
                        Layout.fillWidth: true
                        Layout.preferredWidth: 1
                        Layout.alignment: Qt.AlignTop
                        spacing: 4
                        Label { text: "Fully unlocked" }
                        DateTimeField { id: endField; objectName: "vest.endField"; look: root.look; room: dateFields.width; panelRight: true; Layout.fillWidth: true; hint: "Pick a date"; onMsChanged: root.clearCreateError() }
                    }
                }
                Body {
                    visible: root.cKind !== "milestone"
                    text: "Times are your time (" + Logic.timeZoneName(new Date()) + ")."
                }
                Body {
                    objectName: "vest.pastStartWarning"
                    visible: root.cKind !== "milestone" && Logic.pastStartWarning(root.cKind, startField.ms, root.viewTime()) !== ""
                    text: Logic.pastStartWarning(root.cKind, startField.ms, root.viewTime())
                    color: look.ink
                }
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 6
                    Label { text: "Who receives it" }
                    Field {
                        id: beneficiaryField; objectName: "vest.beneficiaryField"; look: root.look; Layout.fillWidth: true; hint: "Address or LNS name"
                        onTextChanged: { root.payee = null; payeeTimer.restart(); root.clearCreateError() }
                        onAccepted: { payeeTimer.stop(); root.checkPayee("done") }
                        onEditingFinished: { payeeTimer.stop(); root.checkPayee("done") }
                    }
                    Text {
                        objectName: "vest.payeeLine"
                        textFormat: Text.PlainText
                        visible: root.payee !== null
                        Layout.fillWidth: true
                        text: root.payee ? root.payee.text + (Logic.isSelfPayment(root.payee, root.isTokenCreate, findById(root.publicAccounts, root.cCreator), root.tokenPayerAccount) ? " That is the paying account itself: you would pay yourself." : "") : ""
                        color: !root.payee || root.payee.checking || (root.isWalletSigner() && root.payee.proceed) ? look.dim : root.payee.ok ? look.ink : look.alarm
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                        font.weight: root.payee && root.payee.ok ? Font.DemiBold : Font.Normal
                        wrapMode: Text.Wrap
                    }
                    Label { visible: root.cKind !== "milestone"; text: root.isTokenCreate ? "How much (" + root.activeTokenUnit + ")" : "How much" }
                    Field { id: amountField; objectName: "vest.amountField"; look: root.look; visible: root.cKind !== "milestone"; Layout.fillWidth: true; hint: root.isTokenCreate ? Logic.tokenAmountHint(root.activeTokenUnit, root.activeTokenDecimals) : "LEZ, e.g. 1000"; onTextChanged: root.clearCreateError() }
                    Repeater {
                        model: root.cKind === "milestone" ? root.trancheCount : 0
                        delegate: ColumnLayout {
                            required property int index
                            Layout.fillWidth: true
                            spacing: 4
                            Label { text: "Milestone " + (index + 1) + " (" + (root.isTokenCreate ? root.activeTokenUnit : "LEZ") + ")" }
                            RowLayout {
                                Layout.fillWidth: true
                                spacing: 10
                                Field {
                                    objectName: "vest.milestoneField-" + index
                                    look: root.look
                                    Layout.fillWidth: true
                                    hint: "e.g. 500"
                                    text: root.cTranches[index]
                                    onTextChanged: { root.cTranches[index] = text; root.trancheEdits += 1; root.clearCreateError() }
                                }
                                Link { objectName: "vest.removeMilestone-" + index; look: root.look; visible: root.trancheCount > 1; text: "Remove"; onPressed: root.removeTranche(index) }
                            }
                        }
                    }
                    Body {
                        objectName: "vest.milestoneTotal"
                        visible: root.cKind === "milestone"
                        color: look.ink
                        text: (root.trancheEdits, "Total: " + (root.isTokenCreate
                            ? Logic.tokenAmountText(Logic.sumAmounts(root.cTranches.map(function(t) { return Logic.toBase(t, root.activeTokenDecimals) }).filter(function(v) { return v !== "" }).concat(["0"])), root.activeTokenUnit, root.activeTokenDecimals)
                            : Logic.lezText(Logic.sumAmounts(root.cTranches.map(function(t) { return Logic.toBase(t, root.nativeDecimals) }).filter(function(v) { return v !== "" }).concat(["0"])), root.nativeDecimals)))
                    }
                    Action { objectName: "vest.addMilestoneButton"; look: root.look; visible: root.cKind === "milestone"; label: "Add a milestone"; onPressed: { root.cTranches.push(""); root.trancheCount = root.cTranches.length; root.trancheEdits += 1; root.clearCreateError() } }
                }
                ColumnLayout {
                    visible: root.isTokenCreate
                    Layout.fillWidth: true
                    spacing: 8
                    Tick {
                        objectName: "vest.sponsorTick"
                        look: root.look
                        checked: root.cSponsorOn
                        text: "Pay the beneficiary's claim fees from a float you deposit"
                        onToggled: root.cSponsorOn = !root.cSponsorOn
                    }
                    Body {
                        objectName: "vest.sponsorHint"
                        text: Logic.sponsorHint(root.nativeDecimals)
                    }
                    ColumnLayout {
                        visible: root.cSponsorOn
                        Layout.fillWidth: true
                        spacing: 6
                        Label { text: "Float deposit (LEZ)" }
                        Field {
                            id: sponsorDepositField
                            objectName: "vest.sponsorDepositField"
                            look: root.look
                            Layout.fillWidth: true
                            hint: "LEZ, e.g. 12000000"
                            onTextChanged: root.clearCreateError()
                        }
                        Label { text: "Paid per private claim (LEZ)" }
                        Field {
                            id: sponsorPerClaimField
                            objectName: "vest.sponsorPerClaimField"
                            look: root.look
                            Layout.fillWidth: true
                            hint: "LEZ, e.g. 6000000"
                            onTextChanged: root.clearCreateError()
                        }
                    }
                }
                Body { text: "One person per schedule. Several people in one transaction (batch create) isn't offered yet." }

                Tick { objectName: "vest.cancelableTick"; look: root.look; checked: root.cCancelable; text: "You can cancel it later"; onToggled: root.cCancelable = !root.cCancelable }
                Body { text: root.cCancelable ? "Cancelable: until you make it permanent, you can stop it. What hasn't unlocked comes back to you; what has stays theirs." : "Permanent from the start: nobody, you included, can cancel it." }
                Tick { objectName: "vest.transferableTick"; look: root.look; checked: root.cTransferable; text: "They can hand it to someone else"; onToggled: root.cTransferable = !root.cTransferable }
                Body { text: "Transferable: the person receiving can pass the rest of the schedule to another account. This can't be changed later." }

                TechDetails {
                    objectName: "vest.moreOptions"
                    visible: root.cCancelable || root.cKind === "milestone"
                    look: root.look
                    title: "More options"
                    summary: column.width >= 420 ? "Someone else who may cancel or unlock milestones" : ""
                    Body { text: "By default you decide: you can cancel, and you say when a milestone is reached. Name someone else here to give them that job instead, for example a board or a lawyer." }
                    Label { visible: root.cCancelable; text: "Who may cancel (empty: you)" }
                    Field { id: cancelAuthField; objectName: "vest.cancelAuthField"; visible: root.cCancelable; look: root.look; Layout.fillWidth: true; hint: "Address or LNS name"; onTextChanged: root.clearCreateError() }
                    Text {
                        objectName: "vest.cancelAuthError"
                        textFormat: Text.PlainText
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        visible: root.cCancelable && cancelAuthField.text.trim() !== "" && Logic.problemRole(cancelAuthField.text) !== ""
                        text: Logic.problemRole(cancelAuthField.text)
                        color: look.alarm
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                    }
                    Label { visible: root.cKind === "milestone"; text: "Who says a milestone is reached (empty: you)" }
                    Field { id: milestoneAuthField; objectName: "vest.milestoneAuthField"; visible: root.cKind === "milestone"; look: root.look; Layout.fillWidth: true; hint: "Address or LNS name"; onTextChanged: root.clearCreateError() }
                    Text {
                        objectName: "vest.milestoneAuthError"
                        textFormat: Text.PlainText
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        visible: root.cKind === "milestone" && milestoneAuthField.text.trim() !== "" && Logic.problemRole(milestoneAuthField.text) !== ""
                        text: Logic.problemRole(milestoneAuthField.text)
                        color: look.alarm
                        font.family: look.sans
                        font.pixelSize: look.px(14)
                    }
                }

                Body {
                    color: look.ink
                    text: root.isWalletSigner()
                        ? (Logic.createRefusedLine(root.cAssetMode, Logic.tokenCheckProblem(root.customTokenCheck, customTokenField.text)) !== ""
                            ? Logic.createRefusedLine(root.cAssetMode, Logic.tokenCheckProblem(root.customTokenCheck, customTokenField.text))
                            : "Vest shows a confirmation sheet with what will be sent and from which account before signing.")
                        : !root.namesCanCall
                        ? "Create needs Names Wallet 0.18 or later, which can sign a new schedule. Update Names Wallet, then come back."
                        : Logic.tokenWriteProblem(wallet.features, root.isTokenCreate, "create") !== ""
                        ? Logic.tokenWriteProblem(wallet.features, root.isTokenCreate, "create")
                        : Logic.createRefusedLine(root.cAssetMode, Logic.tokenCheckProblem(root.customTokenCheck, customTokenField.text)) !== ""
                        ? Logic.createRefusedLine(root.cAssetMode, Logic.tokenCheckProblem(root.customTokenCheck, customTokenField.text))
                        : root.isTokenCreate
                            ? (root.tokenPayerAccount
                                ? "Names Wallet opens with the schedule for this token's account (" + Logic.labelled(root.tokenPayerAccount.id, root.names) + "). Approve there, then come back here."
                                : "Names Wallet opens with the schedule once this token is held on your account.")
                            : root.cCreator !== ""
                                ? "Names Wallet opens with the schedule. Approve from " + Logic.labelled(root.cCreator, root.names) + " there, then come back here."
                                : "Names Wallet opens with the schedule. Approve there, then come back here."
                }
                Body {
                    objectName: "vest.createFeeNote"
                    visible: root.createAllowed && root.walletCreateSheet === null
                    text: Logic.createFeeNote(root.activeSigner, root.lezFees, root.nativeDecimals)
                }
                Body {
                    objectName: "vest.createClaimWarning"
                    visible: root.createAllowed && text !== ""
                    color: look.alarm
                    text: Logic.createClaimWarning(root.typedLez, root.lezFees, root.nativeDecimals)
                }
                Body {
                    objectName: "vest.createFundsWarning"
                    visible: root.createAllowed && text !== ""
                    color: look.alarm
                    text: Logic.createFundsWarning(root.typedLez, root.lezPayer ? root.lezPayer.balance : null, root.lezFees, root.nativeDecimals)
                }
                Action {
                    objectName: "vest.createButton"
                    visible: root.walletCreateSheet === null && !(root.walletSendJob !== null && root.walletSendJob.kind === "create")
                    look: root.look; strong: true; changes: true; busy: root.busy
                    notifyBlocked: root.pendingSendBlocked
                    // C11: greyed and refusing presses on the same test; the line above says why.
                    enabledNow: root.createAllowed
                    enabled: root.createAllowed
                    label: "Create schedule"
                    busyLabel: root.walletSendJob !== null && root.walletSendJob.kind === "create" ? "Sending…" : "Creating…"; working: root.workingOn === "create"
                    onPressed: root.doCreate()
                    onBlockedPressed: root.showBlockedReason("create", "")
                }
                Body {
                    objectName: "vest.createPendingSendNote"
                    visible: root.pendingSendBlocked && !(root.walletSendJob !== null && root.walletSendJob.kind === "create")
                    text: root.pendingSendRefusalText
                    color: look.dim
                }
                WalletSendStatus {
                    visible: root.walletSendJob !== null && root.walletSendJob.kind === "create"
                    job: root.walletSendJob
                    lineObjectName: "vest.walletCreateSendingLine"
                }
                Sheet {
                    objectName: "vest.walletCreateSheet"
                    visible: root.walletCreateSheet !== null
                    Heading { text: root.walletCreateSheet ? root.walletCreateSheet.sheet.title : "" }
                    Body { text: root.walletCreateSheet ? root.walletCreateSheet.sheet.what : ""; color: look.ink }
                    FactRow { look: root.look; key: "From account"; value: root.walletCreateSheet ? root.walletCreateSheet.sheet.from : "" }
                    Body {
                        objectName: "vest.walletCreateFeeLine"
                        visible: !!(root.walletCreateSheet && root.walletCreateSheet.sheet.feeLine)
                        color: root.walletCreateSheet && !root.walletCreateSheet.sheet.feeOk ? look.alarm : look.dim
                        text: root.walletCreateSheet ? (root.walletCreateSheet.sheet.feeLine || "") : ""
                    }
                    Flow {
                        Layout.fillWidth: true
                        spacing: 8
                        Action {
                            objectName: "vest.confirmWalletCreateButton"
                            look: root.look; strong: true; changes: true; busy: root.busy
                            enabledNow: !(root.walletCreateSheet && root.walletCreateSheet.sheet.feeOk === false)
                            enabled: !(root.walletCreateSheet && root.walletCreateSheet.sheet.feeOk === false)
                            label: root.walletCreateSheet ? root.walletCreateSheet.sheet.button : "Confirm and create"
                            busyLabel: "Creating…"
                            working: root.workingOn === "create"
                            onPressed: root.confirmWalletCreate()
                        }
                        Action {
                            objectName: "vest.cancelWalletCreateButton"
                            look: root.look
                            label: "Cancel"
                            onPressed: root.walletCreateSheet = null
                        }
                    }
                }
                ResultLines { id: createResultLines; objectName: "vest.createResult"; active: root.resultAt === "create" }
            }

            ColumnLayout { id: chainLinesUnderForm; visible: root.chainLinesShown && root.tab === "pay"; Layout.fillWidth: true; spacing: 0 }

            // The receipt of the last create: what was made, between whom, and the proof.
            Sheet {
                id: receiptCard
                visible: root.tab === "pay" && root.receipt !== null
                readonly property var rc: root.receipt ? Logic.receiptOf(root.receipt) : null
                Heading { text: receiptCard.rc ? receiptCard.rc.title : "" }
                Repeater {
                    model: receiptCard.rc ? receiptCard.rc.rows : []
                    delegate: ColumnLayout {
                        required property var modelData
                        required property int index
                        Layout.fillWidth: true
                        spacing: 4
                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 12
                            Text { textFormat: Text.PlainText; text: modelData.key; color: look.dim; font.family: look.sans; font.pixelSize: look.px(14); Layout.preferredWidth: column.width >= 520 ? look.px(120) : -1; Layout.alignment: Qt.AlignTop }
                            Text {
                                textFormat: Text.PlainText
                                Layout.fillWidth: true
                                text: root.shownAddr[index] && modelData.addr ? modelData.addr : modelData.value
                                color: look.ink
                                font.family: root.shownAddr[index] ? look.mono : look.sans
                                font.pixelSize: look.px(root.shownAddr[index] ? 13 : 15)
                                wrapMode: root.shownAddr[index] ? Text.WrapAnywhere : Text.Wrap
                            }
                        }
                        Flow {
                            visible: !!modelData.addr
                            Layout.fillWidth: true
                            spacing: 12
                            Link { visible: !modelData.fullShown; look: root.look; text: root.shownAddr[index] ? "Hide" : "Show"; onPressed: { var m = Object.assign({}, root.shownAddr); m[index] = !m[index]; root.shownAddr = m } }
                            Link { objectName: modelData.key === "Token" ? "vest.receiptCopyTokenLink" : ""; look: root.look; text: Logic.copyLinkText("Copy", modelData.key, root.copiedKey === "receipt:" + index); onPressed: root.copy(modelData.addr, "receipt:" + index) }
                        }
                    }
                }
                Body { objectName: "vest.receiptShareLine"; color: look.ink; text: receiptCard.rc ? receiptCard.rc.share : "" }
                Flow {
                    Layout.fillWidth: true
                    spacing: 20
                    Action { objectName: "vest.receiptDoneButton"; look: root.look; label: "Done"; onPressed: root.receipt = null }
                    Link { objectName: "vest.receiptCopyCodeLink"; look: root.look; height: 38; verticalAlignment: Text.AlignVCenter; visible: !!(root.receipt && root.receipt.code); text: Logic.copyLinkText("Copy schedule code", "Schedule code", root.copiedKey === "receiptCode"); onPressed: root.copy(receiptCard.rc && receiptCard.rc.shareCode ? receiptCard.rc.shareCode : root.receipt.code, "receiptCode") }
                }
            }

            Card {
                visible: root.tab === "pay" && root.canWrite && root.mySchedules.length === 0 && root.chainOpen
                Heading { text: "Nothing paid out yet" }
                Body { text: "Schedules you create appear here, with buttons to cancel them, make them permanent, or unlock a milestone." }
            }

            Card {
                visible: root.tab === "pay" && root.mySchedules.length > 0
                Heading { text: root.hasSigner ? "Schedules you manage" : "Schedules on the chain" }
                SignerNeeded {
                    objectName: "vest.manageNeedsSigner"
                    visible: !root.hasSigner
                    action: "manage"
                }
                Repeater {
                    model: root.mySchedules
                    delegate: ColumnLayout {
                        id: managed
                        required property var modelData
                        objectName: "vest.managedRow-" + managed.modelData.id
                        Layout.fillWidth: true
                        spacing: 6
                        Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: look.line }
                        Text { textFormat: Text.PlainText; Layout.fillWidth: true; wrapMode: Text.Wrap; text: Logic.scheduleTitle(managed.modelData); color: look.ink; font.family: look.sans; font.pixelSize: look.px(16); font.weight: Font.DemiBold }
                        Body { visible: Logic.deploymentLabel(managed.modelData) !== ""; text: Logic.deploymentLabel(managed.modelData) }
                        Body {
                            text: "Receives " + Logic.labelled(managed.modelData.beneficiary, root.names) + " · claimed " + managed.modelData.claimed_display
                                + (managed.modelData.cancelled ? " · cancelled" : Logic.hasPendingClaimForSchedule(managed.modelData, root.pendingClaimState) ? " · claim not final yet" : Logic.isFullyClaimed(managed.modelData) ? " · fully claimed" : managed.modelData.cancelable ? "" : " · permanent")
                        }
                        ColumnLayout {
                            visible: !Logic.isNative(managed.modelData.token)
                            Layout.fillWidth: true
                            spacing: 4
                            FactRow {
                                objectName: "vest.managedToken-" + managed.modelData.id
                                look: root.look; key: "Token"; monospace: true
                                value: Logic.tokenDetailFullText(managed.modelData)
                            }
                            Body {
                                objectName: "vest.managedTokenShareHint-" + managed.modelData.id
                                text: Logic.TOKEN_SHARE_HINT
                            }
                        }
                        Flow {
                            Layout.fillWidth: true
                            spacing: 12
                            Link {
                                objectName: "vest.managedCopyToken-" + managed.modelData.id
                                look: root.look
                                visible: !Logic.isNative(managed.modelData.token)
                                text: Logic.copyLinkText("Copy token id", "Token id", root.copiedKey === "managedToken:" + managed.modelData.id)
                                onPressed: root.copy(Logic.base58Of(managed.modelData.token_base58 || managed.modelData.token), "managedToken:" + managed.modelData.id)
                            }
                            Link { objectName: "vest.managedCopyCode-" + managed.modelData.id; look: root.look; visible: !!managed.modelData.address; text: Logic.copyLinkText("Copy schedule code", "Schedule code", root.copiedKey === "managedCode:" + managed.modelData.id); onPressed: root.copy(Logic.scheduleShareCode(managed.modelData.address, managed.modelData.token), "managedCode:" + managed.modelData.id) }
                        }

                        Flow {
                            visible: root.canWrite && !Logic.isClosed(managed.modelData)
                            Layout.fillWidth: true
                            spacing: 8
                            Action {
                                objectName: "vest.cancelSchedule-" + managed.modelData.id
                                look: root.look; grave: true; changes: true; busy: root.busy
                                notifyBlocked: root.pendingSendBlocked
                                // Vt1 item 6: not offered when nothing is locked (the refund would be 0; only a fee).
                                visible: managed.modelData.cancelable && managed.modelData.mine.cancel_authority && !Logic.nothingToCancel(managed.modelData, root.viewTime())
                                label: "Cancel schedule"; busyLabel: root.walletSendJob !== null && root.walletSendJob.kind === "cancel" ? "Sending…" : "Cancelling…"; working: root.workingOn === "cancel:" + managed.modelData.id
                                onPressed: root.askGrave("cancel", managed.modelData)
                                onBlockedPressed: root.showBlockedReason("manage", String(managed.modelData.id))
                            }
                            Action {
                                objectName: "vest.makePermanent-" + managed.modelData.id
                                look: root.look; grave: true; changes: true; busy: root.busy
                                notifyBlocked: root.pendingSendBlocked
                                // Vt2 item 6: not offered when nothing is locked (it would change nothing; only a fee).
                                visible: managed.modelData.cancelable && (managed.modelData.mine.cancel_authority || managed.modelData.mine.creator) && !Logic.nothingToCancel(managed.modelData, root.viewTime())
                                label: "Make it permanent"; busyLabel: root.walletSendJob !== null && root.walletSendJob.kind === "make_irrevocable" ? "Sending…" : "Updating…"; working: root.workingOn === "irrevocable:" + managed.modelData.id
                                onPressed: root.askGrave("irrevocable", managed.modelData)
                                onBlockedPressed: root.showBlockedReason("manage", String(managed.modelData.id))
                            }
                            Repeater {
                                model: managed.modelData.kind === "milestone" && managed.modelData.mine.milestone_authority ? managed.modelData.tranches : []
                                delegate: Action {
                                    required property int index
                                    objectName: "vest.unlockMilestone-" + managed.modelData.id + "-" + index
                                    look: root.look; changes: true; busy: root.busy
                                    notifyBlocked: root.pendingSendBlocked
                                    visible: !managed.modelData.signalled[index]
                                    label: "Unlock milestone " + (index + 1); busyLabel: root.walletSendJob !== null && root.walletSendJob.kind === "signal_milestone" ? "Sending…" : "Unlocking…"
                                    working: root.workingOn === "signal:" + managed.modelData.id + ":" + index
                                    onPressed: root.doSignal(managed.modelData, index)
                                    onBlockedPressed: root.showBlockedReason("manage", String(managed.modelData.id))
                                }
                            }
                        }
                        WalletSendStatus {
                            visible: root.walletSendJob !== null && (root.walletSendJob.kind === "cancel" || root.walletSendJob.kind === "make_irrevocable" || root.walletSendJob.kind === "signal_milestone") && String(managed.modelData.id) === root.walletSendJob.scheduleId
                            job: root.walletSendJob
                            lineObjectName: "vest.walletManageSendingLine-" + managed.modelData.id
                        }
                        Body {
                            objectName: "vest.managedPendingSendNote-" + managed.modelData.id
                            readonly property bool ownInline: root.walletSendJob !== null && (root.walletSendJob.kind === "cancel" || root.walletSendJob.kind === "make_irrevocable" || root.walletSendJob.kind === "signal_milestone") && String(managed.modelData.id) === root.walletSendJob.scheduleId
                            readonly property string note: !ownInline && root.canWrite && !Logic.isClosed(managed.modelData)
                                ? Logic.schedulePendingSendNote(managed.modelData, root.walletSendJob, root.walletPrivateJob) : ""
                            visible: note !== ""
                            text: note
                            color: look.ink
                            font.weight: Font.Medium
                        }
                        Body {
                            objectName: "vest.nothingToCancel-" + managed.modelData.id
                            visible: root.canWrite && !Logic.isClosed(managed.modelData) && managed.modelData.cancelable && (managed.modelData.mine.cancel_authority || managed.modelData.mine.creator)
                                && Logic.nothingToCancel(managed.modelData, root.viewTime())
                            // One line for whichever of Cancel and Make it permanent is hidden.
                            text: Logic.nothingLockedLine(!!managed.modelData.mine.cancel_authority, !!(managed.modelData.mine.cancel_authority || managed.modelData.mine.creator))
                        }
                        Sheet {
                            id: graveSheet
                            visible: root.sheet !== null && String(root.sheet.schedule.id) === String(managed.modelData.id)
                            readonly property var wSheet: root.sheet && root.isWalletSigner() && String(root.sheet.schedule.id) === String(managed.modelData.id)
                                ? Logic.walletActionSheet(root.sheet.kind, root.sheet, root.names) : null
                            Layout.fillWidth: true
                            Layout.topMargin: 4
                            Heading {
                                text: graveSheet.wSheet ? graveSheet.wSheet.title
                                    : (root.sheet && String(root.sheet.schedule.id) === String(managed.modelData.id) ? Logic.confirmText(root.sheet.kind, root.sheet.schedule, root.names) : "")
                            }
                            Body { visible: graveSheet.wSheet !== null; text: graveSheet.wSheet ? graveSheet.wSheet.what : ""; color: look.ink }
                            FactRow { look: root.look; visible: graveSheet.wSheet !== null; key: "From account"; value: graveSheet.wSheet ? graveSheet.wSheet.from : "" }
                            Flow {
                                Layout.fillWidth: true
                                spacing: 8
                                Action {
                                    objectName: root.sheet && String(root.sheet.schedule.id) === String(managed.modelData.id) ? "vest.confirmGraveButton" : ""
                                    look: root.look; strong: true; grave: graveSheet.wSheet ? graveSheet.wSheet.grave : true; changes: true; busy: root.busy
                                    label: graveSheet.wSheet ? graveSheet.wSheet.button : (root.sheet && root.sheet.kind === "cancel" ? "Cancel schedule" : "Make it permanent")
                                    busyLabel: graveSheet.wSheet ? graveSheet.wSheet.busyLabel : "Working…"
                                    onPressed: root.doGrave()
                                }
                                Action {
                                    objectName: root.sheet && String(root.sheet.schedule.id) === String(managed.modelData.id) ? "vest.keepScheduleButton" : ""
                                    look: root.look
                                    label: "Keep it as it is"
                                    onPressed: root.sheet = null
                                }
                            }
                        }
                        ResultLines {
                            objectName: root.resultAt === "manage" && root.tab === "pay" && String(managed.modelData.id) === root.resultFor ? "vest.manageResult" : ""
                            active: root.resultAt === "manage" && root.tab === "pay" && String(managed.modelData.id) === root.resultFor
                        }
                    }
                }
            }

            Card {
                objectName: "vest.addScheduleByCodeCard"
                visible: Logic.addScheduleByCodeShown(root.tab, root.chainOpen)
                Heading { text: "Add a schedule by code" }
                Body { text: "Schedules paying your accounts show up by themselves. One missing? Paste the schedule code the person paying you has (Vest shows it to them after they create it)." }
                Label { text: "Schedule code" }
                ImportRow {}
                Body {
                    // Vest 0.11.5: a grey Add schedule says why at once, as Create does on Paying out.
                    objectName: "vest.importPendingSendNote"
                    visible: root.pendingSendBlocked && root.busy && !(root.resultAt === "import" && root.resultLine === root.pendingSendRefusalText)
                    text: root.pendingSendRefusalText
                    color: look.dim
                }
                ResultLines { id: importResultLines; objectName: "vest.importResult"; active: root.resultAt === "import" && Logic.addScheduleByCodeShown(root.tab, root.chainOpen) }
            }

            // ── Settings ────────────────────────────────────────────────────────────
            Card {
                id: settingsSigningCard
                visible: root.tab === "settings"
                readonly property var signerPanel: Logic.settingsSignerPanelState(root.walletFolderMode, root.settingsWalletExpanded, root.namesState)
                Heading { text: "Signing" }
                Body { text: "Choose how Vest signs transactions. Names Wallet keeps keys in its own app and shows its own approval screen. A LEZ wallet folder is opened directly by Vest." }
                Body {
                    objectName: "vest.settingsProvingLockLine"
                    visible: root.provingLock.proving
                    color: look.ink
                    text: root.provingLock.reason
                }
                Choice {
                    objectName: "vest.signerNamesChoice"
                    Layout.fillWidth: true
                    label: "Names Wallet (recommended)"
                    detail: root.activeSigner === "names" ? "Connected" : (root.namesState === "otherZone" ? "Wrong network" : (["missing", "none", "unsupported"].indexOf(root.namesState) >= 0 ? "Not found" : "Not connected"))
                    chosen: settingsSigningCard.signerPanel.namesChosen
                    enabledNow: root.provingLock.canChangeSigner
                    onPressed: if (root.provingLock.canChangeSigner) { root.settingsWalletExpanded = false; root.chooseConnectNames() }
                }
                Choice {
                    objectName: "vest.signerWalletChoice"
                    Layout.fillWidth: true
                    label: "Use a LEZ wallet folder"
                    detail: root.walletOpening ? "Opening…" : (root.walletFolderOpen ? (root.accountsLoaded ? "Open" : "Opening…") : (root.walletFolderLocked ? "Locked" : "Local folder"))
                    chosen: settingsSigningCard.signerPanel.walletChosen
                    enabledNow: root.provingLock.canChangeSigner
                    onPressed: if (root.provingLock.canChangeSigner) { root.settingsWalletExpanded = true; root.walletError = "" }
                }

                // Names Wallet controls (unchanged when Names Wallet is in use)
                ColumnLayout {
                    objectName: "vest.settingsNamesPanel"
                    visible: settingsSigningCard.signerPanel.showNamesPanel
                    Layout.fillWidth: true
                    spacing: 8
                    FactRow { look: root.look; visible: wallet.current !== null; key: "Wallet"; value: Logic.walletDisplayName(wallet.current) }
                    Flow {
                        Layout.fillWidth: true
                        spacing: 16
                        Action {
                            objectName: "vest.settingsConnectNamesButton"
                            visible: root.namesState !== "connected"
                            look: root.look; strong: true
                            enabledNow: root.provingLock.canChangeSigner
                            label: "Connect Names Wallet"
                            busyLabel: Logic.CHECKING_NAMES_LABEL
                            working: root.connecting
                            onPressed: root.chooseConnectNames()
                        }
                        Link { objectName: "vest.disconnectLink"; look: root.look; visible: settingsSigningCard.signerPanel.showDisconnectNames; text: "Disconnect Names Wallet"; onPressed: wallet.disconnect(function() { root.onDisconnected() }, function(r) { root.resultAt = ""; root.say(r.error, true) }) }
                        Link { objectName: "vest.changeWalletLink"; look: root.look; visible: wallet.wallets.length > 1; text: "Use another wallet"; onPressed: { wallet.forgetWallet(); root.refresh() } }
                    }
                    Body {
                        objectName: "vest.settingsConnectError"
                        visible: root.connectError !== "" && root.namesState !== "connected"
                        color: look.alarm
                        text: root.connectError
                    }
                    Flow {
                        visible: root.connectError !== "" && root.namesState !== "connected"
                        Layout.fillWidth: true
                        spacing: 16
                        Link {
                            objectName: "vest.settingsConnectUseWalletLink"
                            visible: root.connectErrorKind === "not_installed"
                            look: root.look; height: 38; verticalAlignment: Text.AlignVCenter
                            text: "Use a LEZ wallet folder"
                            onPressed: root.openWalletFolderSettings()
                        }
                        Action {
                            objectName: "vest.settingsOpenNamesButton"
                            visible: Logic.showOpenNamesOnConnectError(root.connectErrorKind, root.namesInstallState, root.namesState)
                            look: root.look
                            label: "Open Names Wallet"
                            busyLabel: "Opening Names Wallet…"
                            working: root.openingNames
                            onPressed: root.openNamesWallet()
                        }
                        Link {
                            objectName: "vest.settingsConnectRetryLink"
                            visible: root.connectErrorKind !== "not_installed"
                            look: root.look; height: 38; verticalAlignment: Text.AlignVCenter
                            text: "Check again"
                            onPressed: root.connectNames()
                        }
                    }
                }

                // LEZ wallet folder controls (open, locked, or setup)
                ColumnLayout {
                    objectName: "vest.settingsWalletPanel"
                    visible: settingsSigningCard.signerPanel.showWalletPanel
                    Layout.fillWidth: true
                    Layout.topMargin: 4
                    spacing: 8
                    FactRow { look: root.look; visible: root.walletFolderOpen; key: "Folder"; value: root.walletDirInput; monospace: true }
                    FactRow { look: root.look; visible: root.walletFolderOpen || root.walletOpening; key: "Status"; value: Logic.walletFolderStatusFromState(root.walletOpening, root.walletFolderOpen, root.accountsLoaded, root.accounts.length) }
                    Body {
                        objectName: "vest.settingsWalletLockedLine"
                        visible: root.walletFolderLocked
                        color: look.ink
                        text: Logic.WALLET_LOCKED_TEXT
                    }
                    ColumnLayout {
                        visible: !root.walletFolderOpen
                        Layout.fillWidth: true
                        spacing: 8
                        Label { text: "Wallet folder" }
                        Field {
                            id: settingsWalletDir
                            objectName: "vest.settingsWalletDir"
                            look: root.look
                            Layout.fillWidth: true
                            code: true
                            hint: Logic.WALLET_FOLDER_HINT
                            text: root.walletDirInput
                        }
                        Label { text: "Password (optional)" }
                        Field {
                            id: settingsWalletPassword
                            objectName: "vest.settingsWalletPassword"
                            look: root.look
                            Layout.fillWidth: true
                            secret: true
                            hint: "Leave empty if the folder is not encrypted"
                            onAccepted: if (root.provingLock.canOpenFolder) root.openWalletFolder(settingsWalletDir.text, settingsWalletPassword.text)
                        }
                    }
                    Body { objectName: "vest.settingsWalletWarning"; text: Logic.WALLET_FOLDER_WARNING }
                    Flow {
                        Layout.fillWidth: true
                        spacing: 12
                        Action {
                            objectName: "vest.settingsOpenFolderButton"
                            visible: !root.walletFolderOpen
                            look: root.look; strong: true; changes: true; busy: root.busy || root.walletOpening
                            enabledNow: root.provingLock.canOpenFolder
                            label: root.walletFolderLocked ? "Unlock" : "Open"
                            busyLabel: "Opening…"
                            working: root.walletOpening
                            onPressed: root.openWalletFolder(settingsWalletDir.text, settingsWalletPassword.text)
                        }
                        Action {
                            objectName: "vest.stopFolderButton"
                            visible: Logic.showStopFolderControl(root.walletFolderOpen)
                            look: root.look; changes: true; busy: root.busy
                            enabledNow: root.provingLock.canCloseFolder
                            label: "Stop using this folder"
                            busyLabel: "Closing…"
                            working: root.workingOn === "walletClose"
                            onPressed: root.closeWalletFolder()
                        }
                        Link {
                            objectName: "vest.settingsStopFolderLink"
                            visible: false
                            look: root.look; height: 38; verticalAlignment: Text.AlignVCenter
                            enabled: root.provingLock.canCloseFolder
                            opacity: enabled ? 1 : 0.55
                            text: "Stop using this folder"
                            onPressed: if (root.provingLock.canCloseFolder) root.closeWalletFolder()
                        }
                    }
                    Body {
                        objectName: "vest.settingsWalletError"
                        visible: root.walletError !== ""
                        color: look.alarm
                        text: root.walletError
                    }
                }
            }

            // ── Settings: Tokens ────────────────────────────────────────────────────
            Card {
                objectName: "vest.settingsTokensCard"
                visible: root.tab === "settings"
                Heading { text: "Tokens" }
                Body {
                    text: root.isWalletSigner()
                        ? "Each token has its own account in your wallet folder. Add a token by its definition address so you can pay it out or receive it."
                        : "Add a token by its definition address so it appears under Paying out even at zero balance. " + Logic.NAMES_RECEIVE_ADDRESS_NOTE
                }
                Body {
                    visible: root.payTokens.length === 0
                    text: "No tokens added yet."
                }
                Repeater {
                    model: root.payTokens
                    delegate: ColumnLayout {
                        id: tokRow
                        required property var modelData
                        required property int index
                        objectName: "vest.settingsTokenRow-" + tokRow.index
                        Layout.fillWidth: true
                        spacing: 4
                        Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: look.line }
                        FactRow {
                            look: root.look; key: "Token"; monospace: true
                            value: Logic.tokenFullLine(Logic.tokenNameOf(tokRow.modelData), tokRow.modelData.definition)
                        }
                        Repeater {
                            model: Logic.settingsTokenAccountLines(tokRow.modelData, root.names, root.tokenHoldings)
                            delegate: Body {
                                required property string modelData
                                required property int index
                                objectName: "vest.settingsTokenAccountLine-" + tokRow.index + "-" + index
                                text: modelData
                            }
                        }
                        Flow {
                            Layout.fillWidth: true
                            spacing: 12
                            Link {
                                look: root.look
                                text: Logic.copyLinkText("Copy token id", "Token id", root.copiedKey === "settingsTok:" + tokRow.modelData.definition)
                                onPressed: root.copy(tokRow.modelData.definition, "settingsTok:" + tokRow.modelData.definition)
                            }
                            Link {
                                look: root.look
                                visible: !tokRow.modelData.hasHolding && !tokRow.modelData.hasAtaHolding && root.addTokenSheet === null
                                text: "Set up account"
                                onPressed: root.openAddToken("settings", tokRow.modelData.definition)
                            }
                            Link {
                                objectName: "vest.settingsRemoveToken-" + tokRow.index
                                look: root.look
                                visible: root.addedTokens.some(function(t) { return t && t.definition === tokRow.modelData.definition })
                                    && !(root.walletSendJob !== null && root.walletSendJob.kind === "add_token")
                                    && root.workingOn !== "add_token"
                                text: "Remove"
                                onPressed: root.removeAddedToken(tokRow.modelData.definition)
                            }
                        }
                    }
                }
                Action {
                    objectName: "vest.settingsAddTokenButton"
                    visible: root.addTokenSheet === null
                    look: root.look; strong: true; changes: true; busy: root.busy
                    label: "Add token"
                    onPressed: root.openAddToken("settings", "")
                }
                AddTokenSheet {
                    objectName: "vest.settingsAddTokenSheet"
                    visible: root.addTokenSheet !== null && root.addTokenSheet.source === "settings"
                }
            }

            TechDetails {
                id: networkDetails
                objectName: "vest.networkDetails"
                visible: root.tab === "settings"
                open: !root.chainOpen || root.namesState === "otherZone"
                look: root.look
                title: "Network"
                summary: root.info && root.info.network && root.info.network.name ? Logic.clean(root.info.network.name) : ""
                FactRow { look: root.look; key: "LEZ"; value: root.info && root.info.network ? root.info.network.lez_version || "" : ""; monospace: true }
                FactRow { look: root.look; key: "RPC"; value: root.info && root.info.network ? root.info.network.rpc || "" : ""; monospace: true }
                FactRow { look: root.look; key: "Chain"; value: root.info && root.info.network ? root.info.network.chain_id || "" : ""; monospace: true }
                FactRow { look: root.look; key: "Zone"; value: root.info && root.info.network ? root.info.network.zone_id || "" : ""; monospace: true }
                FactRow { look: root.look; key: "Vest program"; value: root.info && root.info.network ? root.info.network.program || "" : ""; monospace: true }
                FactRow { look: root.look; key: "Token program"; value: root.info && root.info.network ? root.info.network.token_program || "" : ""; monospace: true }
                FactRow { look: root.look; key: "ATA program"; visible: !!(root.info && root.info.network && root.info.network.ata_program); value: root.info && root.info.network ? root.info.network.ata_program || "" : ""; monospace: true }
                // Vt1 item 4: the earlier deployment, whose schedules are still listed, claimed and cancelled.
                Repeater {
                    model: Logic.earlierVestLines(root.info ? root.info.network : null, root.schedules)
                    delegate: ColumnLayout {
                        id: earlierVest
                        required property var modelData
                        objectName: "vest.earlierVest"
                        Layout.fillWidth: true
                        spacing: 4
                        Body { text: earlierVest.modelData.line; color: look.ink }
                        FactRow { look: root.look; visible: root.earlierFull; key: "Earlier Vest"; value: earlierVest.modelData.program; monospace: true }
                        FactRow { look: root.look; visible: root.earlierFull && earlierVest.modelData.token_program !== ""; key: "Its token program"; value: earlierVest.modelData.token_program; monospace: true }
                        Flow {
                            Layout.fillWidth: true
                            spacing: 12
                            Link { look: root.look; text: root.earlierFull ? "Hide" : "Show"; onPressed: root.earlierFull = !root.earlierFull }
                            Link { objectName: "vest.copyEarlierProgram"; look: root.look; text: Logic.copyLinkText("Copy program", "Program", root.copiedKey === "earlier:" + earlierVest.modelData.program); onPressed: root.copy(earlierVest.modelData.program, "earlier:" + earlierVest.modelData.program) }
                            Link { objectName: "vest.copyEarlierTokenProgram"; look: root.look; visible: earlierVest.modelData.token_program !== ""; text: Logic.copyLinkText("Copy token program", "Token program", root.copiedKey === "earlierToken:" + earlierVest.modelData.token_program); onPressed: root.copy(earlierVest.modelData.token_program, "earlierToken:" + earlierVest.modelData.token_program) }
                        }
                    }
                }
                FactRow { look: root.look; key: "LNS registry"; value: root.info && root.info.network ? root.info.network.lns_registry || "" : ""; monospace: true }
                FactRow { look: root.look; key: "Data folder"; value: root.info ? root.info.data_dir || "" : ""; monospace: true }
                Body { text: "To use another network, give its network file, or change single values below. An empty box keeps the value shown above." }
                Label { text: "Network file" }
                Field { id: networkFileField; objectName: "vest.networkFileField"; look: root.look; Layout.fillWidth: true; code: true; hint: "Empty: the built-in network" }
                Label { text: "RPC" }
                Field { id: rpcField; objectName: "vest.rpcField"; look: root.look; Layout.fillWidth: true; code: true; hint: root.info && root.info.network ? Logic.nowHint(root.info.network.rpc) : "" }
                Label { text: "Chain id" }
                Field { id: chainField; objectName: "vest.chainField"; look: root.look; Layout.fillWidth: true; code: true; hint: root.info && root.info.network ? Logic.nowHint(root.info.network.chain_id) : "" }
                Label { text: "Zone id" }
                Field { id: zoneField; objectName: "vest.zoneField"; look: root.look; Layout.fillWidth: true; code: true; hint: root.info && root.info.network ? Logic.nowHint(root.info.network.zone_id) : "" }
                Label { text: "Vest program" }
                Field { id: programField; objectName: "vest.programField"; look: root.look; Layout.fillWidth: true; code: true; hint: root.info && root.info.network ? Logic.nowHint(root.info.network.program) : "" }
                Label { text: "Token program" }
                Field { id: tokenProgramField; objectName: "vest.tokenProgramField"; look: root.look; Layout.fillWidth: true; code: true; readOnly: root.tokenProgramLocked; hint: root.info && root.info.network ? Logic.nowHint(root.info.network.token_program) : "" }
                Body {
                    objectName: "vest.tokenProgramPinnedNote"
                    visible: root.tokenProgramLocked
                    text: "Pinned by this network. Switch to a local or custom RPC to use another token program."
                }
                Label { text: "LNS registry" }
                Field { id: lnsField; objectName: "vest.lnsField"; look: root.look; Layout.fillWidth: true; code: true; hint: root.info && root.info.network ? Logic.nowHint(root.info.network.lns_registry) : "" }
                Label { text: "Clock program file (only if the network doesn't serve it)" }
                Field { id: clockField; objectName: "vest.clockField"; look: root.look; Layout.fillWidth: true; code: true; hint: "Empty: the network serves it" }
                Body {
                    objectName: "vest.networkProvingLockLine"
                    visible: root.provingLock.proving
                    color: look.ink
                    text: root.provingLock.reason
                }
                Action { objectName: "vest.saveNetworkButton"; look: root.look; label: "Save network settings"; busyLabel: "Saving…"; working: root.workingOn === "settings"; changes: true; busy: root.busy; enabledNow: root.provingLock.canSaveNetwork; onPressed: root.saveNetwork() }
            }

            ResultLines { id: settingsResultLines; objectName: "vest.settingsResult"; active: root.tab === "settings" && root.resultAt === "settings" }

            // The result of the last step, and what happens next (never duplicates claim/create/etc. at the bottom of Settings).
            ResultLines {
                id: pageResultLines
                objectName: "vest.pageResult"
                active: Logic.pageResultActive({
                    tab: root.tab,
                    resultAt: root.resultAt,
                    resultFor: root.resultFor,
                    receiving: root.receiving,
                    selectedId: root.selected !== null ? String(root.selected.id) : "",
                    canWrite: root.canWrite,
                    selectedTransferable: !!(root.selected && root.selected.transferable),
                    selectedClosed: !!(root.selected && Logic.isClosed(root.selected)),
                    myScheduleIds: root.mySchedules.map(function(s) { return String(s.id) }),
                    connected: root.connected
                })
            }
        }
    }

    // ── Parts of this screen (the shared ones are in ./kit) ────────────────────────────

    component SignerNeeded: ColumnLayout {
        id: sn
        property string action: ""
        readonly property var connectStatus: Logic.signerConnectStatus({
            connecting: root.connecting,
            namesState: root.namesState,
            connectError: root.connectError,
            connectErrorKind: root.connectErrorKind,
            namesInstallState: root.namesInstallState
        })
        Layout.fillWidth: true
        Layout.topMargin: 6
        spacing: 8
        Body { text: Logic.needsSignerLine(sn.action); color: root.look.ink }
        Flow {
            Layout.fillWidth: true
            spacing: 12
            Action {
                objectName: sn.objectName !== "" ? (sn.objectName + "ConnectButton") : ""
                look: root.look
                label: "Connect Names Wallet"
                busyLabel: sn.connectStatus.busyLabel
                working: sn.connectStatus.working
                onPressed: root.chooseConnectNames()
            }
            Action {
                objectName: sn.objectName !== "" ? (sn.objectName + "WalletFolderButton") : ""
                look: root.look
                label: "Use a LEZ wallet folder"
                onPressed: root.openWalletFolderSettings()
            }
        }
        Body {
            objectName: sn.objectName !== "" ? (sn.objectName + "Status") : ""
            visible: sn.connectStatus.line !== ""
            color: sn.connectStatus.alarm ? root.look.alarm : root.look.dim
            text: sn.connectStatus.line
        }
        Flow {
            visible: sn.connectStatus.showOpenNames || sn.connectStatus.showCheckAgain
            Layout.fillWidth: true
            spacing: 16
            Action {
                visible: sn.connectStatus.showOpenNames
                look: root.look
                label: "Open Names Wallet"
                busyLabel: "Opening Names Wallet…"
                working: root.openingNames
                onPressed: root.openNamesWallet()
            }
            Link {
                visible: sn.connectStatus.showCheckAgain
                look: root.look; height: 38; verticalAlignment: Text.AlignVCenter
                text: "Check again"
                onPressed: root.namesState === "asking" ? root.readNames() : root.connectNames()
            }
        }
    }

    component ResultLines: ColumnLayout {
        id: rl
        property bool active: false
        property bool copiedTx: false
        readonly property bool seeFinished: Logic.showSeeInFinishedLink(root.resultAt, root.resultFor, root.resultBad, root.resultSent, root.tab, root.schedules, root.hasSigner, root.accountsLoaded, root.pendingClaimState)
        readonly property bool closable: Logic.resultKept(root.resultAt, root.resultBad, root.failedAction !== null, root.resultSent) && root.resultLine !== "" && !root.busy && !(root.pendingAction !== null && root.pendingAction.tx)
        readonly property bool canStopWaiting: rl.active && root.pendingAction !== null && Logic.canStopWaiting(root.pendingAction, root.tick)
        Connections {
            target: root
            function onResultTxChanged() { rl.copiedTx = false }
        }
        visible: active && (root.resultLine !== "" || root.nextLine !== "" || (root.resultBad && root.resultDetail !== ""))
        Layout.fillWidth: true
        spacing: 6
        Text {
            objectName: rl.active ? "vest.resultLine" : ""
            textFormat: Text.PlainText
            visible: root.resultLine !== ""
            Layout.fillWidth: true
            text: (root.pendingAction !== null && root.pendingAction.tx && root.resultTx === String(root.pendingAction.tx))
                ? Logic.namesPendingStatusLine(root.pendingAction, root.currentScanTip)
                : root.resultLine
            color: root.resultBad ? root.look.alarm : (root.resultMuted ? root.look.dim : root.look.ink)
            font.family: root.look.sans
            font.pixelSize: root.look.px(16)
            font.weight: Font.Medium
            wrapMode: Text.Wrap
        }
        Flow {
            visible: (!root.resultBad && root.resultTx !== "") || rl.seeFinished || rl.closable || rl.canStopWaiting
            Layout.fillWidth: true
            spacing: 12
            Link {
                objectName: rl.active ? "vest.resultSeeFinishedLink" : ""
                visible: rl.seeFinished
                look: root.look
                text: "See it under Finished"
                onPressed: root.goToFinishedSchedule(root.resultFor)
            }
            Link {
                objectName: rl.active ? "vest.resultCopyTxLink" : ""
                visible: !root.resultBad && root.resultTx !== ""
                look: root.look
                text: rl.copiedTx ? "Transaction hash copied" : "Copy transaction hash"
                onPressed: { root.copySilent(root.resultTx); rl.copiedTx = true }
            }
            Link {
                objectName: rl.active ? "vest.resultStopWaitingLink" : ""
                visible: rl.canStopWaiting
                look: root.look
                text: "Stop waiting here"
                onPressed: root.detachPendingAction()
            }
            // Vt2 item 1: a send's result stays across tabs; Close puts it away.
            Link {
                objectName: rl.active ? "vest.resultCloseLink" : ""
                visible: rl.closable
                look: root.look
                text: "Close"
                onPressed: root.closeResult()
            }
        }
        Body {
            objectName: rl.active ? "vest.resultStopWaitingNote" : ""
            visible: rl.canStopWaiting
            text: Logic.STOP_WAITING_NOTE
            color: root.look.dim
        }
        Text {
            objectName: rl.active ? "vest.nextLine" : ""
            textFormat: Text.PlainText
            visible: root.nextLine !== ""
            Layout.fillWidth: true
            text: "What happens next: " + root.nextLine
            color: root.look.dim
            font.family: root.look.sans
            font.pixelSize: root.look.px(15)
            wrapMode: Text.Wrap
        }
        Action {
            objectName: rl.active ? "vest.resultOpenNamesButton" : ""
            visible: root.resultBad && root.resultOpenNames
            look: root.look
            label: "Open Names Wallet"
            busyLabel: "Opening Names Wallet…"
            working: root.openingNames
            onPressed: root.openNamesWallet()
        }
        TechDetails {
            visible: root.resultBad && root.resultDetail !== ""
            look: root.look
            FactRow { look: root.look; key: "Detail"; value: root.resultDetail; monospace: true }
        }
    }

    component Card: Rectangle {
        default property alias content: cardColumn.data
        Layout.fillWidth: true
        implicitHeight: cardColumn.implicitHeight + 36
        radius: 8
        color: root.look.card
        border.width: 1
        border.color: root.look.line
        ColumnLayout {
            id: cardColumn
            anchors { left: parent.left; right: parent.right; top: parent.top; margins: 18 }
            spacing: 10
        }
    }

    component Sheet: Card { border.color: root.look.brass }

    component Heading: Text {
        textFormat: Text.PlainText
        Layout.fillWidth: true
        color: root.look.ink
        font.family: root.look.sans
        font.pixelSize: root.look.px(19)
        font.weight: Font.DemiBold
        wrapMode: Text.Wrap
    }

    component Body: Text {
        textFormat: Text.PlainText
        Layout.fillWidth: true
        color: root.look.dim
        font.family: root.look.sans
        font.pixelSize: root.look.px(15)
        lineHeight: 1.2
        wrapMode: Text.Wrap
    }

    component Label: Text {
        textFormat: Text.PlainText
        Layout.fillWidth: true
        Layout.topMargin: 4
        color: root.look.dim
        font.family: root.look.sans
        font.pixelSize: root.look.px(14)
        font.weight: Font.Medium
        wrapMode: Text.Wrap
    }

    // A small drawing of how a kind of schedule unlocks: locked, a cliff, unlocking, fully unlocked.
    component Timeline: Item {
        id: line
        property string kind: "linear"
        Layout.fillWidth: true
        implicitHeight: art.height + 4 + caption.implicitHeight
        onKindChanged: art.requestPaint()
        onWidthChanged: art.requestPaint()
        Canvas {
            id: art
            anchors { left: parent.left; right: parent.right; top: parent.top }
            height: 52
            onPaint: {
                var ctx = getContext("2d")
                ctx.reset()
                var w = width, h = height, base = h - 6, top = 6
                ctx.strokeStyle = root.look.line
                ctx.lineWidth = 1
                ctx.beginPath(); ctx.moveTo(0, base + 0.5); ctx.lineTo(w, base + 0.5); ctx.stroke()
                ctx.strokeStyle = root.look.brass
                ctx.lineWidth = 2
                ctx.beginPath()
                ctx.moveTo(0, base)
                if (line.kind === "cliff-linear") {
                    var c = w * 0.3, atCliff = base - (base - top) * 0.3
                    ctx.lineTo(c, base); ctx.lineTo(c, atCliff); ctx.lineTo(w, top)
                } else if (line.kind === "milestone") {
                    var a = w * 0.25, b = w * 0.6, s1 = base - (base - top) * 0.4
                    ctx.lineTo(a, base); ctx.lineTo(a, s1); ctx.lineTo(b, s1); ctx.lineTo(b, top); ctx.lineTo(w, top)
                } else {
                    ctx.lineTo(w, top)
                }
                ctx.stroke()
            }
        }
        RowLayout {
            id: caption
            anchors { left: parent.left; right: parent.right; top: art.bottom; topMargin: 4 }
            spacing: 8
            Text {
                textFormat: Text.PlainText
                text: line.kind === "milestone" ? "locked" : line.kind === "cliff-linear" ? "locked until the cliff" : "start"
                color: root.look.dim; font.family: root.look.sans; font.pixelSize: root.look.px(12)
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignTop
                wrapMode: Text.Wrap
            }
            Text {
                visible: line.width >= 360
                textFormat: Text.PlainText
                text: line.kind === "milestone" ? "each milestone unlocks a part" : "unlocking"
                color: root.look.dim; font.family: root.look.sans; font.pixelSize: root.look.px(12)
                horizontalAlignment: Text.AlignHCenter
                Layout.alignment: Qt.AlignTop
            }
            Text {
                textFormat: Text.PlainText
                text: "fully unlocked"
                color: root.look.dim; font.family: root.look.sans; font.pixelSize: root.look.px(12)
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignTop
                horizontalAlignment: Text.AlignRight
                wrapMode: Text.Wrap
            }
        }
    }

    component ImportRow: GridLayout {
        id: importRow
        Layout.fillWidth: true
        columns: importRow.width >= 420 ? 2 : 1
        columnSpacing: 8
        rowSpacing: 8
        Field { id: importInput; objectName: "vest.importField"; look: root.look; Layout.fillWidth: true; hint: "Schedule code"; onTextChanged: importField.text = text }
        Action {
            objectName: "vest.importButton"
            look: root.look; changes: true; busy: root.busy
            notifyBlocked: root.pendingSendBlocked
            label: "Add schedule"; busyLabel: "Adding…"; working: root.workingOn === "import"
            onPressed: { importField.text = importInput.text; root.doImport() }
            onBlockedPressed: root.showBlockedReason("import", "")
        }
        Connections { target: importField; function onTextChanged() { if (importField.text === "") importInput.text = "" } }
    }
    TextInput { id: importField; visible: false }

    component Choice: Rectangle {
        id: choice
        property string label: ""
        property string detail: ""
        property string mark: ""                // vt1 item 2: "Earlier Vest (VESTTEST)"
        property bool chosen: false
        property bool enabledNow: true
        property bool selectable: true
        readonly property bool narrow: width < 420
        readonly property bool live: selectable && enabledNow
        signal pressed()
        implicitHeight: Math.max(42, grid.implicitHeight + 16)
        radius: 6
        color: live && choiceArea.containsMouse ? root.look.raised : "transparent"
        border.width: 1
        border.color: selectable && chosen ? root.look.brass : root.look.line
        opacity: enabledNow ? 1 : 0.55
        activeFocusOnTab: live
        Accessible.role: selectable ? Accessible.Button : Accessible.StaticText
        Accessible.name: label
        Accessible.checked: selectable && chosen
        Keys.onSpacePressed: if (live) pressed()
        Keys.onReturnPressed: if (live) pressed()
        GridLayout {
            id: grid
            anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; leftMargin: 12; rightMargin: 12 }
            columns: choice.narrow ? (choice.selectable ? 2 : 1) : (choice.selectable ? 3 : 2)
            columnSpacing: 10
            rowSpacing: choice.narrow && choice.detail !== "" ? 4 : 0
            Rectangle {
                visible: choice.selectable
                implicitWidth: 14; implicitHeight: 14; radius: 7
                Layout.alignment: choice.narrow ? Qt.AlignTop : Qt.AlignVCenter
                Layout.topMargin: choice.narrow ? 3 : 0
                color: choice.chosen ? root.look.brass : "transparent"
                border.width: 1
                border.color: choice.chosen ? root.look.brass : root.look.dim
            }
            ColumnLayout {
                Layout.fillWidth: true
                Layout.minimumWidth: 0
                spacing: 2
                Text {
                    textFormat: Text.PlainText
                    Layout.fillWidth: true
                    Layout.minimumWidth: 0
                    text: choice.label
                    color: root.look.ink
                    font.family: root.look.sans
                    font.pixelSize: root.look.px(15)
                    wrapMode: Text.WrapAtWordBoundaryOrAnywhere
                    elide: Text.ElideNone
                }
                Text {
                    objectName: "vest.choiceMark"
                    visible: choice.mark !== ""
                    textFormat: Text.PlainText
                    Layout.fillWidth: true
                    Layout.minimumWidth: 0
                    text: choice.mark
                    color: root.look.dim
                    font.family: root.look.sans
                    font.pixelSize: root.look.px(14)
                    wrapMode: Text.Wrap
                }
            }
            Text {
                visible: choice.detail !== ""
                textFormat: Text.PlainText
                Layout.columnSpan: choice.narrow ? (choice.selectable ? 2 : 1) : 1
                Layout.fillWidth: choice.narrow
                Layout.leftMargin: choice.narrow && choice.selectable ? 24 : 0
                text: choice.detail
                color: root.look.dim
                font.family: root.look.sans
                font.pixelSize: root.look.px(14)
                wrapMode: choice.narrow ? Text.Wrap : Text.NoWrap
            }
        }
        MouseArea { id: choiceArea; anchors.fill: parent; hoverEnabled: choice.selectable; enabled: choice.selectable && choice.enabledNow; cursorShape: choice.selectable && choice.enabledNow ? Qt.PointingHandCursor : Qt.ArrowCursor; onClicked: choice.pressed() }
    }

    component ChoiceInline: Rectangle {
        id: ci
        property string label: ""
        property bool chosen: false
        signal pressed()
        implicitWidth: ciText.implicitWidth + 24
        implicitHeight: 34
        radius: 6
        color: ci.chosen ? root.look.raised : (ciArea.containsMouse ? root.look.raised : "transparent")
        border.width: 1
        border.color: ci.chosen ? root.look.brass : root.look.line
        activeFocusOnTab: true
        Accessible.role: Accessible.Button
        Accessible.name: ci.label
        Accessible.checked: ci.chosen
        Keys.onSpacePressed: ci.pressed()
        Keys.onReturnPressed: ci.pressed()
        Text { id: ciText; textFormat: Text.PlainText; anchors.centerIn: parent; text: ci.label; color: root.look.ink; font.family: root.look.sans; font.pixelSize: root.look.px(15); font.weight: Font.Medium }
        MouseArea { id: ciArea; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: ci.pressed() }
    }

    // One entry of the menu: a label and, for Claimable and Unvested, a count. `inline`: in the
    // narrow window's row at the top.
    component MenuItem: Rectangle {
        id: item
        property string label: ""
        property int count: -1
        property bool active: false
        property bool inline: false
        signal pressed()
        implicitWidth: itemRow.implicitWidth + 24
        implicitHeight: inline ? 36 : 40
        radius: 6
        color: item.active ? root.look.raised : (itemArea.containsMouse ? root.look.raised : "transparent")
        border.width: item.inline || item.activeFocus ? 1 : 0
        border.color: item.active || item.activeFocus ? root.look.brass : root.look.line
        activeFocusOnTab: true
        Accessible.role: Accessible.Button
        Accessible.name: item.label + (item.count > 0 ? ", " + item.count : "")
        Keys.onSpacePressed: item.pressed()
        Keys.onReturnPressed: item.pressed()
        Rectangle { visible: item.active && !item.inline; anchors { left: parent.left; top: parent.top; bottom: parent.bottom; topMargin: 8; bottomMargin: 8 } width: 3; radius: 1; color: root.look.brass }
        RowLayout {
            id: itemRow
            anchors { fill: parent; leftMargin: 12; rightMargin: 12 }
            spacing: 8
            Text { textFormat: Text.PlainText; Layout.fillWidth: !item.inline; text: item.label; color: item.active ? root.look.ink : root.look.dim; font.family: root.look.sans; font.pixelSize: root.look.px(16); font.weight: Font.DemiBold; elide: Text.ElideRight }
            Rectangle {
                visible: item.count > 0
                implicitWidth: Math.max(implicitHeight, badge.implicitWidth + 12)
                implicitHeight: root.look.px(20)
                radius: height / 2
                color: root.look.brass
                Text { id: badge; anchors.centerIn: parent; textFormat: Text.PlainText; text: String(item.count); color: root.look.slate; font.family: root.look.sans; font.pixelSize: root.look.px(13); font.weight: Font.DemiBold }
            }
        }
        MouseArea { id: itemArea; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: item.pressed() }
    }

    // Reusable background wallet-folder send progress line + Copy transaction id link.
    component WalletSendStatus: ColumnLayout {
        id: wss
        property var job: null
        property string lineObjectName: ""
        readonly property bool canStopWaiting: wss.job !== null && Logic.canStopWaiting(wss.job, root.tick)
        Layout.fillWidth: true
        spacing: 4
        Body {
            objectName: wss.lineObjectName
            text: wss.job !== null ? Logic.walletSendingLine(wss.job.startedAt, root.tick, wss.job.pollNote, wss.job.stepLabel, wss.job.txHash, wss.job.includedBlock, wss.job.confirmations, wss.job.finalityDepth, root.currentScanTip) : ""
            color: root.look.ink
            font.weight: Font.Medium
        }
        Flow {
            visible: !!(wss.job && wss.job.txHash) || wss.canStopWaiting
            Layout.fillWidth: true
            spacing: 12
            Link {
                objectName: wss.lineObjectName !== "" ? (wss.lineObjectName + "CopyTx") : ""
                visible: !!(wss.job && wss.job.txHash)
                look: root.look
                text: Logic.copyLinkText("Copy transaction id", "Transaction id", root.copiedKey === "sendTx:" + (wss.job ? wss.job.txHash : ""))
                onPressed: root.copy(wss.job ? wss.job.txHash : "", "sendTx:" + (wss.job ? wss.job.txHash : ""))
            }
            Link {
                objectName: wss.lineObjectName !== "" ? (wss.lineObjectName + "StopWaiting") : ""
                visible: wss.canStopWaiting
                look: root.look
                text: "Stop waiting here"
                onPressed: root.detachCurrentSend(wss.job)
            }
        }
        Body {
            objectName: wss.lineObjectName !== "" ? (wss.lineObjectName + "StopWaitingNote") : ""
            visible: wss.canStopWaiting
            text: Logic.STOP_WAITING_NOTE
            color: root.look.dim
        }
    }

    // Inline "Add token" sheet used from Settings, Paying out and a token schedule paying you.
    component AddTokenSheet: Sheet {
        id: ats
        readonly property var view: root.addTokenSheet && root.addTokenSheet.plan
            ? Logic.addTokenPlanView(root.addTokenSheet.plan, root.nativeDecimals, root.hasSigner) : null
        readonly property bool runningHere: root.walletSendJob !== null && root.walletSendJob.kind === "add_token"
        readonly property bool namesSentHere: !!(root.addTokenSheet && root.addTokenSheet.namesRequest && Logic.isSentWaiting(root.addTokenSheet.namesRequest))
        Heading { text: ats.view ? ats.view.title : "Add token" }
        Body {
            objectName: ats.visible ? "vest.addTokenIntroLine" : ""
            visible: Logic.addTokenIntroLine(ats.view) !== ""
            text: Logic.addTokenIntroLine(ats.view)
        }
        Label { text: "Token definition address" }
        Field {
            id: atsField
            objectName: ats.visible ? "vest.addTokenField" : ""
            look: root.look
            Layout.fillWidth: true
            code: true
            hint: "Paste the token's definition address"
            text: root.addTokenSheet ? (root.addTokenSheet.input || "") : ""
            onTextChanged: {
                if (root.addTokenSheet && text !== (root.addTokenSheet.input || ""))
                    root.addTokenSheet = Object.assign({}, root.addTokenSheet, { input: text, plan: null, error: "" })
            }
            onAccepted: root.checkAddToken(text)
        }
        Action {
            objectName: ats.visible ? "vest.addTokenCheckButton" : ""
            visible: ats.view === null && !ats.runningHere
            look: root.look; busy: root.busy
            label: "Check token"
            busyLabel: "Checking…"
            working: !!(root.addTokenSheet && root.addTokenSheet.checking)
            onPressed: root.checkAddToken(atsField.text)
        }
        Body {
            objectName: ats.visible ? "vest.addTokenCheckWaitLine" : ""
            visible: !!(root.addTokenSheet && root.addTokenSheet.checking && root.addTokenSheet.checkStartedAt > 0)
            text: root.addTokenSheet && root.addTokenSheet.checkStartedAt > 0
                ? Logic.checkTokenWaitLine(root.addTokenSheet.checkStartedAt, root.tick) : ""
            color: look.dim
        }
        Body {
            objectName: ats.visible ? "vest.addTokenErrorLine" : ""
            visible: !!(root.addTokenSheet && root.addTokenSheet.error)
            color: look.alarm
            text: root.addTokenSheet ? (root.addTokenSheet.error || "") : ""
        }
        FactRow {
            objectName: ats.visible ? "vest.addTokenInfoLine" : ""
            visible: ats.view !== null
            look: root.look; key: "Token"; monospace: true
            value: ats.view ? ats.view.tokenLine : ""
        }
        FactRow {
            objectName: ats.visible ? "vest.addTokenAddressLine" : ""
            visible: ats.view !== null && ats.view.fixedAddress !== ""
            look: root.look; key: ats.view ? ats.view.addressLabel : "Fixed address"; monospace: true
            value: ats.view ? ats.view.fixedAddress : ""
        }
        Flow {
            visible: ats.view !== null && (ats.view.tokenId !== "" || ats.view.fixedAddress !== "")
            Layout.fillWidth: true
            spacing: 12
            Link {
                look: root.look
                visible: ats.view !== null && ats.view.tokenId !== ""
                text: Logic.copyLinkText("Copy token id", "Token id", root.copiedKey === "atsTok:" + (ats.view ? ats.view.tokenId : ""))
                onPressed: root.copy(ats.view ? ats.view.tokenId : "", "atsTok:" + (ats.view ? ats.view.tokenId : ""))
            }
            Link {
                look: root.look
                visible: ats.view !== null && ats.view.fixedAddress !== ""
                text: Logic.copyLinkText(ats.view ? ats.view.copyAddressLabel : "Copy fixed address", ats.view ? ats.view.copiedAddressLabel : "Fixed address", root.copiedKey === "atsAddr:" + (ats.view ? ats.view.fixedAddress : ""))
                onPressed: root.copy(ats.view ? ats.view.fixedAddress : "", "atsAddr:" + (ats.view ? ats.view.fixedAddress : ""))
            }
        }
        Body {
            objectName: ats.visible ? "vest.addTokenFallbackLine" : ""
            visible: !!(root.addTokenSheet && root.addTokenSheet.fallbackLine)
            color: look.ink
            font.weight: Font.Medium
            text: root.addTokenSheet && root.addTokenSheet.fallbackLine ? root.addTokenSheet.fallbackLine : ""
        }
        FactRow {
            objectName: ats.visible ? "vest.addTokenSupplyLine" : ""
            visible: ats.view !== null && ats.view.supplyLine !== ""
            look: root.look; key: "Supply"
            value: ats.view ? ats.view.supplyLine : ""
        }
        Body {
            objectName: ats.visible ? "vest.addTokenStepsLine" : ""
            visible: ats.view !== null && ats.view.stepsLine !== ""
            color: look.ink
            text: ats.view ? ats.view.stepsLine : ""
        }
        Body {
            objectName: ats.visible ? "vest.addTokenFeeLine" : ""
            visible: ats.view !== null && ats.view.feeLine !== ""
            text: ats.view ? ats.view.feeLine : ""
        }
        Body {
            objectName: ats.visible ? "vest.addTokenShortfallLine" : ""
            visible: ats.view !== null && ats.view.shortfallLine !== ""
            color: look.alarm
            text: ats.view ? ats.view.shortfallLine : ""
        }
        WalletSendStatus {
            visible: ats.runningHere
            job: root.walletSendJob
            lineObjectName: ats.visible ? "vest.addTokenProgressLine" : ""
        }
        Body {
            objectName: ats.visible ? "vest.addTokenNamesStatusLine" : ""
            visible: !!(root.addTokenSheet && root.addTokenSheet.namesRequest && !ats.runningHere)
            text: root.addTokenSheet && root.addTokenSheet.namesRequest
                ? Logic.requestLine(root.addTokenSheet.namesRequest, "the account set-up") : ""
            color: look.ink
        }
        Link {
            look: root.look
            visible: !!(root.addTokenSheet && root.addTokenSheet.namesRequest && Logic.requestTx(root.addTokenSheet.namesRequest) !== "" && !ats.runningHere)
            text: Logic.copyLinkText("Copy transaction id", "Transaction id", root.copiedKey === "atsNamesTx:" + (root.addTokenSheet && root.addTokenSheet.namesRequest ? Logic.requestTx(root.addTokenSheet.namesRequest) : ""))
            onPressed: root.copy(root.addTokenSheet && root.addTokenSheet.namesRequest ? Logic.requestTx(root.addTokenSheet.namesRequest) : "", "atsNamesTx:" + (root.addTokenSheet && root.addTokenSheet.namesRequest ? Logic.requestTx(root.addTokenSheet.namesRequest) : ""))
        }
        Flow {
            Layout.fillWidth: true
            spacing: 8
            Action {
                objectName: ats.visible ? "vest.addTokenConfirmButton" : ""
                visible: ats.view !== null && !ats.runningHere && !ats.namesSentHere
                look: root.look; strong: true; changes: true; busy: root.busy
                enabledNow: ats.view !== null && ats.view.canProceed
                enabled: ats.view !== null && ats.view.canProceed
                label: ats.view ? ats.view.buttonLabel : "Add token"
                busyLabel: "Adding…"
                working: !!(root.addTokenSheet && root.addTokenSheet.working)
                onPressed: root.confirmAddToken()
            }
            Action {
                objectName: ats.visible ? "vest.addTokenCancelButton" : ""
                visible: true
                look: root.look
                label: ats.runningHere || ats.namesSentHere ? "Close" : "Cancel"
                onPressed: root.closeAddToken()
            }
        }
    }
}
