# Manual real-hardware test plan (no game launches until approval)

Scope: 2–4 players, controllers, native + Proton on Wayland (KWin 6 /
Hyprland / niri; reference: CachyOS + KDE Plasma). Offscreen smoke tests
do **not** prove any of these behaviors — they only prove code paths run.

## Preconditions

- [ ] Fresh `cargo build --locked --release` of the tree under test.
- [ ] `scripts/check.sh` passes before hardware work.
- [ ] No `sudo` / `install.sh --with-net` / `systemctl` by the agent;
      privileged steps are run by the user.
- [ ] Record compositor, kernel, gamescope version, Proton version,
      controller models, and GPU in the log before each run.

## Per run (record pass/fail + evidence)

1. **Launch**: game starts via `splitgames run` / GUI; each seat's tile
   appears at the expected geometry; `--prefer-vk-device` / upscaler
   (`fsr`/`nis`/`sgsr`) flags are visible in the launch log.
2. **Tile / chord / stop**: tile boundaries match `layout.rs` output;
   exit chord (all seats) stops all seats; `splitgames stop` stops
   cleanly with no orphan gamescope/bwrap processes.
3. **Gamepad / hidraw isolation**: each controller drives only its seat;
   swapping pads mid-run does not cross inputs; hidraw remapping is
   per-seat (no seat sees another seat's pad).
4. **Audio isolation**: each seat's audio sink is isolated; no seat
   hears another seat's audio; mute/unmute per seat works.
5. **Native vs Proton**: same checks for a native Linux game and a
   Proton game; verify `compat-report.jsonl` (opt-in) entries and that
   the `verified` badge appears only when all probes pass.
6. **Performance**: cgroups v2 `cpu.weight` / `io.weight` files under
   `/sys/fs/cgroup/splitgames/<slug>/seat-<n>` show the configured
   weights; frame-gen toggle (lsfg-vk 2.1.0 / MAKO 5.9.0) is only
   enabled when the user attested installation.
7. **Registry (Task 1)**: `splitgames verify-registry` exits 0 for the
   published `.sgh` + `index.json`, 10 for bad schema, 30 for tampered
   archive / bad signature, 31 for a forbidden binary.

## Recording

- One row per run: date, compositor, game (native/Proton), player count,
  controllers, result, log path. Never commit logs, paths, usernames,
  or game files.
- A run is only "passed" when all seven sections above are observed on
  real hardware — not inferred from unit tests.
