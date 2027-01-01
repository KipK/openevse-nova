"""Margins of upper bounds on comfort (a value published, an answer, a name lookup, a reconnection, a scan): on a shared
GitHub runner the emulator can lose a second, and these margins are the emulator's, not the spec's. Each use keeps the
spec's figure in its bound and in a printed line, so that a drift stays visible. Never for a bound on current, pause,
Off, link loss, heartbeat, load shedding, authorization, update or memory."""

# A value or a connection awaited: twice the second that can be lost.
EMU_SLACK_S = 2.0
EMU_SLACK_MS = 2000
# A refusal that must not wait: added to 1 s, and short of what waiting would take (1.7 s or more at its users).
BUSY_SLACK_S = 0.5
