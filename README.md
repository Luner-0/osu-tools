# osu-tools

List, rename and tag osu!**lazer** skins, and manage your beatmap
collections, directly in the `client.realm` database where lazer keeps them.

**osu! must be closed while renaming or editing collections.** A backup of `client.realm` is made
before every write.

## Download

Grab the latest build from [Releases](https://github.com/Luner-0/osu-tools/releases):

| File | Platform |
|---|---|
| `osu-tools-<version>-Windows.exe` | Windows: a single ~8 MB exe, no install needed. Uses the WebView2 runtime that ships with Windows 10/11. SmartScreen may warn because it's unsigned (*More info → Run anyway*). |
| `osu-tools-<version>-Linux` | Linux: `chmod +x osu-tools-*-Linux && ./osu-tools-*-Linux`. Needs `webkit2gtk-4.1` (Arch: `sudo pacman -S webkit2gtk-4.1`). |

`LICENSES.txt` on the release page lists the licences of the third-party code
built into the binaries.

## Using the app

The window lists all your skins. Renaming works like Windows Explorer:
double-click a name (or select it and press **F2**), then **Enter** to accept
or **Esc** to cancel. **Right-click** opens a menu with *Rename*, *Edit
metadata…*, *Edit sprites…*, *Duplicate* and *Delete* (also the **Del** key). Deleting asks first and only marks the skin as
deleted; osu! removes it for good on its next start. The box at the top
filters the list.

- **Metadata:** *Edit metadata…* edits a skin's name and creator, and shows
  its ID and type. Like renames, the changes are pending until you save.
- **Sprites:** press **Enter** (or right-click → *Edit sprites…*) to see every
  file in the skin as a thumbnail grid. Drop an image onto a sprite to replace
  it, drop files on the grid (or *Add files…*) to add them, ✕ to remove. ✎ (or
  double-click) opens the file in your default image editor; each time you
  save it there, the change shows up in the grid. ⤓ (or right-click →
  *Download…*) saves a copy of the file wherever you like. **Save** (**Ctrl+S**) writes
  it all to osu! in one go, after a backup.
- **Duplicate:** right-click → *Duplicate* makes a copy named "… (copy)" and
  selects it. It's written to osu! right away (after a backup), takes no extra
  disk space, and is independent: editing or deleting one skin doesn't touch
  the other.
- **Save / undo:** renames are only written to osu! when you press **Save**
  (**Ctrl+S**), all at once with a single backup. Unsaved skins are shown
  in pink. **Undo** (**Ctrl+Z**) and **Redo** (**Ctrl+Y**) step through
  your changes.
- **Tags:** add prefix and suffix tags (e.g. `[NM]`) in the panel on the
  right. Drag a tag onto a skin to add it; click a tag to toggle it on the
  selected skin.
- **Multi-select:** **Ctrl+click** (or Alt+click) to select several skins; tags then apply
  to all of them.

### Collections

The **Collections** tab (top left) manages osu!lazer's beatmap collections,
the ones shown in song select. Like skins, every change is staged until you
press **Save** (**Ctrl+S**), with a single backup, and **Undo** / **Redo** work.

- **Left:** your collections, with how many maps each has and how many of
  those aren't installed (*missing*). **+** (**Ctrl+N**) makes a new one;
  double-click or **F2** renames; **Del** deletes. **Ctrl+click** / **Shift+click**
  selects several.
- **Right:** the maps in the selected collection (artist, title, difficulty,
  mapper, stars, mode, status). Maps you don't have installed show as their
  MD5 hash and *missing*; tick **Missing only** to list just those. Select maps
  and press **Del** to remove them, or drag them onto another collection to
  copy them (hold **Shift** while dropping to move them).
- **Add beatmaps…** (**Ctrl+F**) searches your installed maps. Besides words, it
  understands `stars>5`, `stars<=6.5`, `mode=taiko` (osu, taiko, catch, mania)
  and `status=ranked` (ranked, loved, qualified, approved, pending, wip,
  graveyard). Double-click a result to add it, pick several and press **Add**,
  or **Add all results**.
- **Right-click** a collection (or several) for: *Duplicate*, *Merge selected
  into new*, *Intersect* (maps in all of them), *Difference* (this one minus
  the others), *Inverse* (installed maps that aren't in the selection), *Export
  as collection.db…*, *Save map list…*, *Save missing maps list…* (text files)
  and *Download missing maps*.
- **Download missing maps:** the **Download N** button (or right-click on
  missing maps or collections) downloads the maps you don't have. The cloud
  button at the top of the collection list downloads every missing map from
  all your collections at once (it asks first). The app never starts osu! on
  its own: if osu! is already open, the maps are passed to it as they arrive;
  otherwise they wait, and **Import N** sends them all to osu! in one go when
  you press it (starting osu! if needed). You can cancel at any point and keep
  what's done. A collection
  only stores each map's MD5 hash, so the app asks the public beatmap mirror
  [catboy.best](https://catboy.best) (falling back to
  [osu.direct](https://osu.direct)) which beatmap set it belongs to, then
  downloads each set once. Maps that were updated or deleted since they went
  into the collection can't be found by their old hash. If osu! isn't
  installed in the usual place, Import opens the downloads folder and you drag
  the `.osz` files into osu!. It sends the map hashes and set IDs to the
  mirror, nothing else.
- **Browse osu!Collector:** the globe button (**Ctrl+B**) lists the public
  collections on [osu!Collector](https://osucollector.com): the most popular
  ones, the newest, or whatever you search for. You can also paste a link to a
  collection. Click one to see its maps and how many you have; **Ctrl+click**
  picks several. *Add to my collections…* lets you choose where each one goes,
  like an import; *Save as .db…* saves a `collection.db` file instead. No
  account needed. Maps you don't have can then be downloaded as above.
- **Import** (⤓) loads one or more `collection.db` files (from osu!stable,
  CollectionManager, friends…) into the collections you already have in
  lazer. For every collection in the files you pick where it goes: one of your
  existing collections, a new collection, or skip. Collections with the same
  name as one of yours go there by default; *Set all to* sends them all to one
  place. Maps already in the target are skipped. You can also **drop
  `collection.db` files** onto the list, or straight onto one of your
  collections to put them there. On Windows the file picker opens in
  osu!stable's folder if it's installed. **Export** (⤒)
  writes the selected collections (or all) as a `collection.db` that osu!stable
  and other tools can read.

### Where things live

| | Windows | Linux |
|---|---|---|
| Skin database | `%APPDATA%\osu\client.realm` | `~/.local/share/osu/client.realm` (or `$XDG_DATA_HOME/osu`) |
| Backups | `%APPDATA%\osu-tools\backups` | `~/.config/osu-tools/backups` |
| Downloaded maps | `%APPDATA%\osu-tools\downloads` | `~/.config/osu-tools/downloads` |

Only the 2 newest backups are kept. Downloaded maps wait there until you import them; once passed to osu! they're removed a day later. (Settings, tags and backups from the
old *osu-skin-renamer* versions are moved over on first start.)

The app finds osu! automatically, including a custom location set in
lazer's settings (*Change folder location*, read from `storage.ini`) and
Flatpak lazer (`~/.var/app/sh.ppy.osu/data/osu`). If it still can't find
it, click **📁 osu! folder** and pick the folder that contains
`client.realm`; the app remembers it.

## Command line

Run the exe with a command instead of no arguments:

```
osu-tools list
```
Shows all skins with their IDs. Every command accepts `--db <path>` (the
`client.realm` file or the folder containing it) to use a different database.

### Edit, copy or delete a single skin

```
osu-tools set --id <guid> --name "New name"
osu-tools set --id <guid> --creator "New creator"
osu-tools duplicate --id <guid> --name "My version"   # --name is optional
osu-tools delete --id <guid>
```

### Bulk rename from a list (recommended)

```
osu-tools export
```
Writes `names.tsv` (ID → name). Edit the names in the second column
(tab-separated); lines you don't want to change can be deleted or left as
they are. Then:

```
osu-tools apply --dry-run   # preview
osu-tools apply             # apply
```

### Collections

```
osu-tools collections                          # list them, with missing-map counts
osu-tools collections export [collection.db]   # all collections as an osu!stable collection.db
osu-tools collections import collection.db --dry-run
osu-tools collections import collection.db     # merge by name into lazer (backup first)
osu-tools collections import https://osucollector.com/collections/44   # the same, from osu!Collector
```

### Bulk rename with a regex

```
osu-tools rename --match "^Aristia" --replace "ARST" --dry-run
osu-tools rename --match "\s+$" --replace ""        # strip trailing spaces
```

## Building from source

Written in Rust. The UI is `src/index.html` shown in the system webview
(WebView2 / WebKitGTK); the database is accessed through realm-core's C API,
compiled from source and linked statically.

```
git clone --depth 1 --branch v20.1.2 https://github.com/realm/realm-core.git vendor/realm-core
git -C vendor/realm-core submodule update --init --depth 1 src/external/sha-1 src/external/sha-2
cargo build --release      # → target/release/osu-tools(.exe)
cargo test --release
```

Needs CMake and a C++ compiler (MSVC on Windows). On Linux also the
`webkit2gtk-4.1` and `gtk3` dev packages.

realm-core **v20.1.2** is the core inside osu!lazer's Realm .NET 20.1.0. If
lazer upgrades Realm, bump this tag (here and in the release workflow).

Pushing a tag like `v2.0.0` runs a GitHub Actions workflow that builds the
Windows exe and the Linux binary and attaches them to the release.

## Safety

- The app only goes online when you download maps (catboy.best / osu.direct) or
  browse osu!Collector. It isn't affiliated with any of them.
- Built-in skins (Argon, Triangles, Classic, …) are never touched.
- Collections only change the `BeatmapCollection` table; beatmaps themselves
  are only read, never changed.
- Format upgrades are disabled, so the database can never be upgraded to a
  format lazer can no longer read. If lazer uses a newer format than this
  tool's realm-core, the tool stops with a clear error and can't break anything.
- To restore a backup: close osu!, then copy the newest file from the
  backups folder back to `client.realm` (see *Where things live*).

## License

All rights reserved, see [LICENSE](LICENSE): you may use the release
binaries for free, but not copy, change or redistribute the code without
permission. The binaries also contain third-party code
(Rust crates and [realm-core](https://github.com/realm/realm-core), Apache-2.0);
their licences are in `LICENSES.txt` on each release, generated by the release
workflow from `licenses/`.

Not affiliated with or endorsed by ppy.
