## Decisions

### D1. The press and the release must both be outside
A `click` on the backdrop has the `<dialog>` itself as its target. It is not enough: a slider dragged past the edge of the window and released there also gives a `click` on the `<dialog>`. So the window closes only when the pointer went down outside its box too.

### D2. Our own handler, not `closedby="any"`
The attribute does this natively, but Safari may not have it, and the window must behave the same everywhere. A few lines in the one component that both windows share.

### D3. On every screen size
On a phone the window is a sheet at the bottom and the dimmed page above it does the same. Values not applied are lost, as with Close.
