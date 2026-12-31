# Third-Party Notices & Pinned Upstream References

This project references the following upstream repositories at pinned commit SHAs:

## 1. `id-software/DOOM`
- **Repository:** https://github.com/id-software/DOOM
- **Pinned Reference Commit:** `a77dfb96cb91780ca334d0d4cfd86957558007e0`
- **License:** GNU General Public License v2.0 (GPL-2.0)
- **Usage:** Reference semantics for fixed-point math (`16.16`), 35 Hz tic simulation,
  the 256-entry `RN_TABLE` RNG sequence, WAD/BSP binary structures, player physics,
  sector thinkers, weapons, and monster behavior.
- **Notice:** No proprietary id Software IWADs (`DOOM.WAD`, `DOOM2.WAD`, etc.) are
  bundled or distributed with this repository.

## 2. `freedoom/freedoom`
- **Repository:** https://github.com/freedoom/freedoom
- **Pinned Release Tag:** `v0.13.0`
- **Pinned Commit:** `cfb8644b1a8dc7d7d2177e6a892ccaa2922bdaae`
- **Release Asset:** `https://github.com/freedoom/freedoom/releases/download/v0.13.0/freedoom-0.13.0.zip`
- **License:** Modified BSD (BSD-3-Clause style; see `COPYING.txt` extracted into
  `assets/freedoom/` by `scripts/fetch_freedoom.sh` or `scripts/fetch_freedoom.ps1`).
- **Usage:** Default open-licensed IWADs (`freedoom1.wad`, `freedoom2.wad`) for
  gameplay, testing, CI smoke checks, benchmarking, and documentation screenshots.
