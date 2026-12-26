## Context

M4 item 2 of the plan. The codec already has a text command (`Command::LcdPrint`) and its limits. Nothing uses it.

## Facts

| # | Fact | Source |
|---|---|---|
| F1 | `$F0 0` stops the controller's own writing until its restart; `$F0 1` gives it back and redraws | `rapi_proc.cpp` |
| F2 | During a fault the controller writes all the same; in a hard fault `$FP` is refused | `Update`, `case 'P'` |
| F3 | The text cannot hold `$`, `^`, `*` or `:`, and a frame has at most 10 words: at most 5 spaces with Nova's sequence number | `check_lcd_text` |
| F4 | Today's check also refuses leading, trailing and double spaces, so a shorter text cannot erase a longer one | same |
| F5 | `$FB` sets the backlight colour, 0 for off; on a monochrome display any colour lights it | `LcdSetBacklightColor` |
| F6 | The controller's own text costs no RAPI traffic; upstream writes with the same three commands | upstream `docs/lcd.md` |

## Decisions

### D1 Off by default
The controller's display works today without Nova. Whoever turns this on wants more information and accepts F1: a text that stays if Nova stops.

### D2 A frame buffer, not a queue
A text module makes the two lines wanted; the link compares them with what was last acknowledged and sends the shortest difference when it has nothing else to do. Nothing piles up, and a lost write is corrected by the refresh of both lines every 60 s.

### D3 Erasing by blanks
Runs of spaces split the words of the frame (F3, F4). The probe tells how many the controller restores correctly with a sequence number. The codec then gets a separate "blank n characters" command; the text check stays strict.

### D4 No colon
Hours are written 22.00: the colon starts the sequence number (F3).

### D5 The text module is pure and host-tested
State, settings, language and time give two lines and a colour. Every text is checked at compile time or by a test over all states for its 16 characters. French has no accents: the character set of the display is not known for every board.

### D6 Priority
Below the polls. At most 4 commands per second leaves the 1 s meter poll untouched.

## Failure modes

| Failure | Result |
|---|---|
| Nova stops for good | the last text stays until the controller restarts; described in the guide |
| Nova restarts | planned: given back first; crash: taken over again after the sync |
| Link down | nothing sent; both lines written again after the resync |
| Values stale | left out, or the state "unknown" on the first line |
| Controller restart | F1: its own text, then taken over |

## Risks / Trade-offs

- [A frozen "charging" text after a failure of Nova] → D1; the controller still shows its faults by itself (F2).
- [More traffic on the safety link] → D6, random tests of the deadlines, and a long run by hand before archiving.
- [Image size of two languages] → short texts, size recorded.
