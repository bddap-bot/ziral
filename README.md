# ziral

A Bevy game. Design in progress: see DESIGN.md.

Toy 1 runs at https://bddap-bot.github.io/ziral/ and natively with `nix-shell --run 'cargo run'`.

`sim` owns the deterministic simulation and compound forms. `editor` turns gestures into replayable inputs and manages selection, dragging, tapes, portals and cards. `visual` supplies images and coordinates to `ui` and `world`, which compile independently. The root crate wires them together, plays sound and stores saves. Run `nix-shell --run 'cargo test -p ziral-sim -p ziral-editor'` to test the first two without building the renderer. For pointer changes alone use `nix-shell --run 'cargo test -p ziral-editor gesture::'`.

Run `nix-shell --run 'cargo run'` and leave the window open. Native debug play checks the two shaders in `world/src`, the PNGs used by the game, `src/zoom.txt` and `src/controls.toml` every 100 ms. Set a positive multiplier in the zoom file to set the current and starting magnification. For native debug play only, set `pan_speed` to a positive drag multiplier and `hover_seconds` to the delay before a stationary pointer opens a card. Rust changes still require a restart. Release builds, the browser and scripted shots use the embedded assets.

For local browser edits run `nix-shell --run './web/build.sh --dev'` and serve `web/dev` over HTTP. This skips Binaryen. Use the default build for frame measurements and deployment.

Run `nix-shell --run ./web/build.sh` to refresh `web/dist`. The build regenerates the browser bindings and keeps the two most recently used optimized game modules in the Cargo target directory. A page edit can reuse a matching module. Changes to the module, optimizer or build script require optimization again.

Every workspace crate denies Clippy's `all` group, undocumented unsafe blocks and lint allowances without a reason; `sim` and `editor` forbid unsafe code.

Sessions record automatically in the shipped page. Open a record with the existing import action to replay it. The build SHA must match; keep the checkout for that SHA when analyzing an older record.

For native replay, run `cargo run -- --replay /path/to/record.json` from that checkout. Space pauses playback. G advances to the next recorded tick and S returns to the preceding tick; the camera remains free to pan and zoom.

M marks a moment without changing the game. `cargo run -- --analyze /path/to/record.json` prints marks and their thirty-second windows, with the frame times inside each.

Play in the web interface; recording needs no link or credential. The page creates a random session ID, retains pending inputs locally, and uploads every five seconds and seals a final chunk when the page is hidden or closed. Reloading retries retained records. `web/records-endpoint` fixes the public receiver node ID at build time; `ZIRAL_RECORDS_ENDPOINT` overrides it for a build. The browser transport and receiver both belong to ziral.

Install the receiver with `cargo install --path records --locked`. Run `ziral-records --key-file "$HOME/.config/ziral-records/key" serve --directory "$HOME/.local/state/ziral-records"`. `ziral-records --key-file "$HOME/.config/ziral-records/key" identity` prints its public node ID. Ban a session with `ziral-records ban <session-id> --directory "$HOME/.local/state/ziral-records"`. Sessions directly in the directory are bounded to 1024 files and 1 GiB; a new upload past either bound deletes the least recently updated sessions there, so move a record into a subdirectory to keep it. Banned sessions stay in place and do not count. Files have mode 600 beneath a mode-700 directory. Copy a record to the matching build for replay or analysis.

`cargo run -- --analyze record.json` prints first placement/bond/automated-recipe times, backpressure entries per minute, tape edits per arm, untouched palette rows, hesitation before each act, hover-card dwell, steps within each stall's ±15-second window, paused seconds, frame-time percentiles with the counts of frames longer than 1/60 s and longer than 1.5/60 s, and mark windows. Times use the recorded clock. Imported contents and preview steps do not count as milestone achievements. Tape-edit arm numbers survive relocation; importing a layout introduces new occurrences. A repeated blocked tick is still the same stall. Hesitation is time since the previous resolved act, not an inference about intent.

`nix-shell --run './web/build.sh && node web/bench.mjs'` runs the busy-scene frame benchmark on the native build and the web build; each passes when two consecutive thirty-second windows have no frame longer than 1/60 s. Other work on the machine lengthens its frames, so run it on an otherwise idle machine. `node web/bench.mjs https://bddap-bot.github.io/ziral/` measures the deployed page from a checkout at the deployed commit, since the analyzer reads only its own build's records. Opening the page at `#bench` runs the benchmark scene until reload; its autosave stays apart from the saved world, and its record is never uploaded.

Run the full test suite with `nix-shell --run 'cargo test --no-run && MALLOC_ARENA_MAX=2 cargo test -- --test-threads=2'`. Building first keeps the allocator limit off the compiler processes. The test run uses two threads and two glibc allocation arenas to reduce retained capture memory. Cargo builds at most six crates concurrently; the editor tests skip optimization for faster rebuilds. The test profile retains line-number debug information, debug assertions and overflow checks.

Render tests and the native benchmark share the deadline in
`web/render-timeout-seconds`. Run tests in `nix-shell` so the timeout debugger
is available. Each serialized render holds a cancellable watchdog through
teardown. On expiry it prints the test name and the watched thread’s GDB stack on Linux
(all threads on other platforms), then exits the test process unsuccessfully: a deadlocked
renderer cannot be safely reused by later tests. Stack collection has a
15-second kill limit. Successful renders cancel the watchdog immediately.
