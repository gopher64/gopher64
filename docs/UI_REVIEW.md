# UI review

The launcher and pause menu follow the layout of snes9xgx (header, list on the left, details on the right, button hints at the bottom, a flat settings list) with an N64 green theme. The review used the `ui-guidelines` search tool (design system query "game console emulator launcher dark green", plus the ux domain for focus, contrast and target size) and the screens in `docs/screenshots`.

## What the guidelines asked for and what the UI does

| Guideline | Result |
| --- | --- |
| Dark background, green primary, light foreground, muted secondary text | Background `#051009` to `#0D2717`, primary `#2ECC71`, text `#E8F5EC`, dim text `#8FB09C` (`src/gui/theme.rs`) |
| Text contrast at least 4.5:1 | Enforced by `text_and_buttons_meet_contrast_targets` for text, dim text, accent and the selected card label |
| Visible focus on every operable control | The selected row is filled with the primary color and carries a glow; the dark label on it passes 4.5:1 |
| Everything reachable without a pointer | Menus use only D-pad, A, B, L and R; covered by the navigation tests in `src/gui/tests.rs` |
| Do not rely on color alone | Button hints show the letter (A, B, L, R) inside the colored circle; the toggles show their value in text |
| No emoji as icons | Icons are drawn shapes and letters |
| Large targets | Rows are about 60 px tall on the 1280x720 canvas; body text is about 24 px, readable from a couch |
| Motion | Nothing animates except the key repeat of held directions (delay 24 frames, then every 5) |
| Typography | Chakra Petch (SIL OFL, bundled in `assets/fonts`), a squared techno face in the same family of mood as the suggested Orbitron, with weights that stay legible at TV size |

## Not applied

The generated design system targets web landing pages (hero, call to action, hover states). Pointer hover, touch target minimums and responsive breakpoints do not apply to a controller driven 1280x720 console UI, so they were left out.

## Open

The review was done on the screens rendered by the host tests, not on a TV or the GamePad. Legibility on the real GamePad (854x480) is expected to hold because the canvas is scaled to 2/3 and the text is large, but it has not been looked at on a device.
