# Working on ziral

Edit by subtraction: resolve a problem by deleting code; a tactical patch over a symptom is not accepted. One implementation per thing, never two alive.

The history of a codebase should not be encoded in or inferrable from the codebase itself. Systems at rest should look as if they were designed this way from the start. Exceptions exist, including git history and changelogs. Implications include immediate refactors to simplify and remove old patterns, and immediate sweeps and cleanups of code and documentation included with each modification.

Delete code comments; keep only a why the code cannot show.

A landing on `main` completes when the `pages` workflow succeeds for that commit.
Report a failed workflow before retrying. [test-map.json](test-map.json) selects
covering checks.

Keep Bevy out of `sim`; it is the lockstep simulation. Keep drawing, sound and storage out of `editor`; its tests run without the renderer.

`nix-shell --run 'cargo run --release --example paint -- [--generator CMD] [MACHINE...]'`
regenerates machine sprites. A generator is any command run as `CMD OUT.png SIDE
LAYOUT.png [SIBLING.png]` with the prompt on stdin; it writes a square image of the layout repainted
and prints its cost in USD. `art/paint/openrouter.sh MODEL` reaches every OpenRouter
image model through `OPENROUTER_API_KEY`; `art/paint/layout.sh` returns the layout
itself. The command takes each sprite's alpha from the returned image, masks it to its hex footprint,
rejects an off-aspect return, one without alpha, a painted surround, or an arm whose layout ball moved off its hand tile, clears the ball, and writes
`art/machines/<name>/albedo.png`. Keep each caption in
[art/machines/manifest.toml](art/machines/manifest.toml) a declarative picture of a few
dozen words; machine sprites carry no writing.

## Headless iteration

Enter `nix-shell` once at the root. A fresh `cargo build --locked` took about
eight minutes cold and one minute with a reused Cargo target. For consecutive
trusted checkouts set `CARGO_TARGET_DIR` to the same absolute directory before
entering the shell. Finish using the old checkout before creating the new one.
Keep separate targets for concurrent work or when switching back to older files.

| Command | Coverage | Approximate time inside the shell |
| --- | --- | --- |
| `./agent test editor gesture::` | Build and test pointer input without a renderer | Under a second cached, about 70 s with cold test dependencies |
| `./agent still micro board.png` | Render the initial scene offscreen | 4 s warm, plus about 21 s to rebuild after an editor change |
| `./agent clip micro 1 board.mp4` | Record whole seconds at 60 fps, four simulation ticks per second | 8 s warm for one second |

Use new output names and choose scenes from `src/shot/scenes.rs`. For tests,
choose `sim` for rules, `editor` for input and replay, `game` for integration
and gallery checks, or `paint` for sprite generation. Omit the filter for all
tests in that target. Pages builds the browser game. Run the full native suite
in the [README](README.md) for cross-crate changes.

GPU contention can dominate render times. Check the selected adapter after
Vulkan loader warnings. Run frame measurements alone with the optimized build.
Live reload can interrupt a debug frame, and busy systems can underrun audio.

## Boundaries

Keep this project independent. Reference other projects only as declared, versioned
dependencies, exposing names and versions rather than internals. Give shared services
neutral project-owned names. Exclude deployment-specific paths, addresses, service
or queue names, credentials, camera frames and private renders. Before landing,
inspect the diff for undeclared project references and deployment details.

Every landing runs the deterministic rendered gallery and its mechanical gates in `cargo test`; the manifest retains the complete native suite where its covering rule requires it. If `gallery/hashes.txt` differs from `.gallery/test/hashes.txt`, run `nix-shell --run 'gallery/critic.sh .gallery/test'`, resolve every changed scene below eight, and copy `.gallery/test/approved-hashes.txt` to `gallery/hashes.txt` in the same change. Repeat the tests after updating the hashes. Quote only changed scenes and their scores in the landing comment; with no changed frames, use `gallery unchanged`. Never invoke the critic for unchanged frames. Judgements persist in ignored `.gallery/reviews`, so retries do not pay again for unchanged evidence.
