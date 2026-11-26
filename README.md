# gta6-victor

Julio's build for running his own GTA 6 Xbox Series dump on PC (RTX 4080, i9-13900KF, 32 GB).

Base: the Belobug VIctory fork (VIctory by Marvisak and contributors, victory-fork by fxceless,
avatarmanz, Belobug), GPL. Our changes on top are the latest commits on `main`:

- Overlay: fixed a crash on hybrid (P/E core) CPUs; added a SHADERS line (building / new / done).
- Kelvaroq patch 0044 ported: plain in-process copies for host destinations (`VICTORY_COPY_PLAIN`, on).
- NVIDIA view heap: probe the largest heap the GPU takes; `VICTORY_CAPPED_DYNAMIC_SLOTS`
  gives the game more of the 1,000,000 view slots (black textures past slot 737,855).

## Play

`launchers/Play GTA 6 (Ours).bat` (copy to `D:\Games\GTA6`): gets the newest `main`, builds
(release), and runs with the tuned settings. The build log goes to `D:\Games\GTA6\ours_build_log.txt`,
the game log to `D:\Games\GTA6\ours_log.txt`.

`launchers/Longer GPU timeout (fix device removed).reg`: raises the Windows GPU timeout to 60 s
(needs a restart; `Undo GPU timeout.reg` reverts it).
