# Take a screenshot

Press your screenshot key, drag over the part you want, and the editor opens with it. Without a key, open Pentad Capture and press **Select area**. The **⋯** button next to it has the other ways that work on your desktop.

While you select: **Enter** takes the whole screen, **Esc** or a right click leaves without a picture.

## Set the key

The command is the same everywhere. On KDE Plasma use the app's own action instead, as described below.

```sh
pentad-capture-iced --area
```

- **GNOME, Ubuntu:** Settings → Keyboard → View and Customize Shortcuts → Custom Shortcuts. Add the command and press the key you want. To use Print, first give GNOME's own "Take a screenshot interactively" another key in the Screenshots group.
- **KDE Plasma:** System Settings → Keyboard → Shortcuts → Add New → Application → Pentad Capture, then give **Select Area** the key. Do not add it as a Command: Plasma 6.6 then asks for permission and paints the pointer into the picture. To use Print, first take it off Spectacle.
- **Hyprland:** bind the command to Print in your Hyprland configuration.
- **Sway:** `bindsym Print exec pentad-capture-iced --area`

## What differs between desktops

- **Hyprland, Sway and other wlroots desktops:** with `grim` and `slurp` installed you select on the live screen.
- **GNOME and Plasma:** these desktops do not let an app draw over the live screen. The desktop takes one picture, you select on it, and only your part goes to the editor. The picture of the whole desktop is removed as soon as it has been read.
- **On Plasma** the package's menu entry asks KWin for its own screenshot service, the one Spectacle uses. Then there is no permission question and the pointer stays out of the picture. Started without that entry, for example from a build folder or, on Plasma 6.6, by a shortcut of the kind Command, Capture asks the portal instead, and Plasma's portal always paints the pointer in.
- **The first time on GNOME** it asks whether Pentad Capture may take screenshots. If you deny it, allow it later in the privacy settings, or use **Desktop picker**, which needs no permission.
- **Several displays** arrive from GNOME and Plasma as one picture, so they are shown together, smaller, while you select.

## Commands of the Qt version

The rest of this page is about the first version, `pentad-capture`.

Start it from the application menu. **Screenshot…** asks your desktop to open its own selector. KDE Plasma, GNOME and other desktops may expose different region, screen or window choices in that selector. Pentad does not choose on your behalf. A missing portal, denial, closing the selector or an error never starts a second capture. The desktop must have a working Screenshot portal v2 and PyGObject.

On eligible native Wayland sessions, **Native capture…** offers:

- **Region** (needs `grim` + `slurp`): drag a region with the compositor's selector. Escape cancels.
- **Screen** (`grim`): choose the exact output name; disappearing outputs fail rather than capturing another screen.
- **Window area (visible pixels)** (`grim` + `slurp`, Hyprland/Sway only): choose a current visible window's rectangle. This is a screenshot of that visible area, including any overlapping pixels, not an isolated window buffer. If the area changes before the screenshot request, choose again. Other compositors may provide window selection in their portal chooser instead.
- **All displays** (`grim`): captures the compositor-composed layout; negative origins, output gaps and differing scales are handled by `grim`, not rounded or stitched by Pentad. Large images that exceed the editor's size limits are rejected.

The native controls are not offered inside Flatpak or on unsupported sessions. Eligibility is not a guarantee of screen capture protocol support; errors stay explicit. Capture never uploads or copies an image automatically. It opens a private PNG in the editor for you to review, edit and export. Use the delay selector (0, 3, 5 or 10 seconds) to start the request later. The countdown is before the screenshot or selector; Escape in the editor cancels the countdown.

### Set your own screenshot shortcuts

Pentad does not claim global keys or overwrite compositor configuration. Assign the appropriate command in your desktop's existing shortcut settings. Examples:

```sh
pentad-capture --capture portal
pentad-capture --capture region
pentad-capture --capture screen
pentad-capture --capture screen --output DP-1 --delay 3
pentad-capture --capture window
pentad-capture --capture all
```

Screen output names must match a currently visible display exactly. Without `--output`, screen mode opens the output chooser. Native-only modes show an actionable error if they are unavailable; they never fall back to another acquisition route. Delay accepts 0–10 seconds. Existing PNGs can be opened via `pentad-capture /absolute/path.png` instead.

For KDE Plasma use System Settings → Keyboard → Shortcuts; for GNOME use Settings → Keyboard → View and Customize Shortcuts → Custom Shortcuts. On Hyprland/Sway/Niri, bind the command using your compositor's own configuration syntax (check its installed version); do not remove your old screenshot bindings until the new command works. For a Flatpak install, configure the generic portal action using its application command, not the native modes.

### Verification limits

The included native tests execute the installed helper and real subprocess protocol against synthetic PNGs and selector/monitor fixtures, including negative geometry, no-capture cancellation, output validation, and UI loading. This does not establish real screenshot support across desktop versions, mixed scale or compositors. On physical/nested desktop sessions, test each available mode, cancellation, delayed capture, multiple monitors including mixed scales and disconnected outputs, and clipboard behavior. Keep the existing desktop screenshot utility until it works on your session.
