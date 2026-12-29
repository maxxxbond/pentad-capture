# Native first-observed-window test (Hyprland)

This is a user-run test tool, not a result. It never requests a screenshot, reads
clipboard contents, installs packages, or changes compositor configuration.
Use a synthetic fixture and a clean test desktop. It runs only when `--run` is
explicitly supplied. It starts and closes new subprocess groups; review all
manifest commands first. Do not run on an editor with unsaved work.

1. Install the exact versions you intend to compare using normal trusted distro
   or project release instructions. Verify each candidate accepts the input PNG.
2. Open the fixture manually once per app. In another terminal run
   `hyprctl -j clients | jq -r '.[] | [.class, .mapped, .pid] | @tsv'` and identify
   the class of the new correct editor window. Do not copy window titles or other
   desktop metadata into published results. Close the editor completely.
3. Create a JSON manifest with one entry per supported app. The `window_class`
   value is a regular expression **matched against the whole class**. Use the
   exact observed value (escape any regex metacharacters). Do not use a pattern
   such as `.*`. `argv` must contain the `{input}` placeholder, and must be a fixed
   argument list with no shell execution. Example (placeholder names intentionally
   not runnable without review):

```json
{
  "apps": [
    {"name": "Pentad Qt", "version": "0.1.0rc1", "argv": ["pentad-capture", "{input}"], "window_class": "REPLACE_WITH_OBSERVED_CLASS"},
    {"name": "Pentad Rust", "version": "REPLACE_WITH_EXACT_COMMIT", "argv": ["/path/to/pentad-capture-iced", "{input}"], "window_class": "REPLACE_WITH_OBSERVED_CLASS"},
    {"name": "Satty", "version": "0.23.1", "argv": ["satty", "--filename", "{input}"], "window_class": "REPLACE_WITH_OBSERVED_CLASS"},
    {"name": "Swappy", "version": "1.8.0", "argv": ["swappy", "-f", "{input}"], "window_class": "REPLACE_WITH_OBSERVED_CLASS"}
  ]
}
```

Flameshot is excluded from the local-file test unless an exact tested build exposes
raw-file input; it belongs to the separate acquisition workflow comparison. Confirm
Spectacle `-E` and Ksnip file open in the actual installed versions before adding.

4. Run after closing all competing frontends and heavy jobs. Start with **30 fresh
   processes** per version for publication-quality startup distribution, then retry
   only under documented identical conditions if there was a failure. The runner
   rotates contenders; it does not drop failed runs. Longer settle periods improve
   memory sampling but do not equal steady-state memory under real interaction.

```sh
python3 native_startup.py --manifest reviewed.json --input desktop-1080.png \
  --output startup-1080.json --runs 30 --settle-s 10 --run
```

Repeat with 4K. Record actual desktop version, physical device, GPU and driver,
scale, display resolution/refresh, package source/hash and test conditions in the
publication record. The raw report deliberately omits private window titles and
full binary paths. It counts only matching new windows whose PID belongs to the
launched session/process group. Singleton launches or detached processes can be
blocked/unverified; that is preferable to accepting the wrong window. If an app
intentionally delegates to an existing daemon, design a distinct warm workflow test.

The measurement is **process-to-observed mapped window**, with polling uncertainty.
It is not first pixel presented, input-to-photon, screenshot acquisition time, or
clipboard time. `RSS` is sampled group RSS, potentially double-counting shared
pages; `PSS` is summed only if available for all sampled members. No hardware
numbers were fabricated in cloud. Controlled tests verify group identity, timeouts,
cleanup, matching and reporting, not a physical Hyprland run.
