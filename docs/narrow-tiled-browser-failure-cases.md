# Narrow tiled browser window — failure cases (issue #23)

Measured on a real Omarchy / Hyprland desktop (1920×1080, scale 1, Chromium 158):
when Hyprland tiles Chromium into a narrow slot (`466×249`, narrower than
Chromium's ~520 px minimum window width), Hyprland reports `rect = 466×249`
while Chromium reports `outer = 520×249` and `inner = 520×162`. Hyprland draws
the surface flush top-left at 1:1 scale and clips the overflowing right 54 px;
pointer clicks inside the visible `466×249` region land with 0 px error.

Every way the fix or refusal could fail (written before the implementation):

1. **Narrow tiled click refused when height matches:** A Chromium window tiled
   narrower than its minimum width (`rect = 466×249`, `outer = 520×249`,
   `inner = 520×162`, `zoom = 1`) still refuses `browser_act` click and
   `computer_act` element-ref click on an element inside the visible `0..466`
   width, or maps it to the wrong desktop coordinates.
2. **Short tiled click refused when width matches:** A Chromium window tiled
   shorter than its minimum height (`rect = 941×200`, `outer = 941×260`,
   `inner = 941×173`, `zoom = 1`) still refuses a click on an element inside
   the visible `0..200` height.
3. **Click lands outside the clipped right strip:** In a narrow tiled window
   (`rect = 466×249`, `outer = 520×249`), an element located in the clipped
   right strip (`x * zoom >= 466`, e.g. `x = 490`) is clicked anyway, sending
   the pointer outside `win.rect` instead of refusing before input
   (`execution_not_started: true`).
4. **Click lands outside the clipped bottom strip:** In a short tiled window
   (`rect = 941×200`, `outer = 941×260`, `inner = 941×173`, `top = 87`), an
   element located in the clipped bottom strip (`top + y * zoom >= 200`, e.g.
   `y = 130` → `local_y = 217`) is clicked anyway instead of refusing before
   input.
5. **Zoomed narrow tiled window miscalculates the clip boundary:** At
   `zoom = 1.25` in a `466×508` tile (`outer = 520×508`, `inner = 416×336.8`),
   a visible element (`x = 200` → `local_x = 250 < 466`) is refused or clicked
   at the wrong point, OR a clipped element (`x = 390` → `local_x = 487.5 >= 466`)
   slips through because raw CSS `x` was compared to `rect.width` instead of
   `x * zoom`.
6. **True HiDPI / scaling mismatch slips through:** When `outer` exceeds `rect`
   on BOTH axes (`rect = 466×249`, `outer = 932×498` — a 2× scaling mismatch),
   it is mistaken for tiled clipping instead of refused before input.
7. **Window larger than page slips through:** When `rect` is larger than `outer`
   on one axis (`rect = 600×508`, `outer = 520×508`), it is mistaken for tiled
   clipping instead of refused before input.
8. **Side panel or bottom DevTools slips through in a narrow tiled window:** In
   a narrow tiled window (`rect = 466×508`, `outer = 520×508`), a side panel
   (`inner = 320×421`) or bottom-docked DevTools (`inner = 520×200`) is not
   refused.
9. **Circular refusal advice:** Any `page_point` refusal (size disagreement,
   clipped element, side panel, bottom DevTools) still tells the caller
   `use computer_act on the browser window` (circular when `computer_act` was
   called with a `b*` page element ref), omits the mismatched dimensions, or
   omits actionable non-circular next steps (maximize/widen the window, or
   pixel coordinates from a fresh `computer_observe` image).
10. **`browser_act` scroll in a narrow tiled window:** Scrolling a visible
    element in a narrow tiled window falls back to scrolling with no point
    (`at: None`) instead of targeting the element; scrolling an element in the
    clipped strip sends the wheel outside `win.rect` instead of falling back
    to `at: None`.
11. **Non-positive / out-of-bounds coordinates:** Negative `x` or `y` (putting
    the mapped point left of or above the window) or non-positive `zoom` /
    window dimensions are not refused before input.

