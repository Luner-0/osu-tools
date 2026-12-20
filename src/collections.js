// Collections view: edits osu!lazer's beatmap collections (BeatmapCollection in
// client.realm) through gui.rs. Uses call / setStatus / contextMenu / errMsg
// from index.html. Changes are staged locally and written on Save, like skins.
(() => {
  const $ = (id) => document.getElementById(id);
  const listEl = $("coll-list"), mapsEl = $("map-list"), countEl = $("count");
  const HINT = "Drag maps onto a collection to copy them (Shift moves) · drop collection.db files on a collection to import · right-click for more";
  const ROW = 30;

  let loaded = false, loading = null;
  let cols = [];               // [{id, name, hashes}] — objects and hash arrays are never changed in place
  let saved = new Map();       // id → {name, hashes} as in the database
  const info = new Map();      // md5 → beatmap info, or null when not installed
  let sel = new Set(), selId = null;       // selected collections; selId is the primary one
  let mapSel = new Set(), mapAnchor = null; // selected maps (md5) in the right pane
  let undoStack = [], redoStack = [];
  let busy = false, renaming = false;

  const isColl = () => document.body.classList.contains("coll");
  const byName = (a, b) => a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: "base" });
  const same = (a, b) => a === b || (a.length === b.length && a.every((x, i) => x === b[i]));
  const isDirty = (c) => { const s = saved.get(c.id); return !s || s.name !== c.name || !same(s.hashes, c.hashes); };
  const current = () => cols.find((c) => c.id === selId) || null;
  const selected = () => cols.filter((c) => sel.has(c.id));
  const uniq = (arr) => { const seen = new Set(); return arr.filter((h) => !seen.has(h) && seen.add(h)); };
  const plural = (n, w) => `${n} ${w}${n === 1 ? "" : "s"}`;

  function changes() {
    const out = cols.filter(isDirty).map((c) => ({ id: c.id, name: c.name, hashes: c.hashes }));
    for (const id of saved.keys()) if (!cols.some((c) => c.id === id)) out.push({ id, delete: true });
    return out;
  }
  window.collDirtyCount = () => (loaded ? changes().length : 0);

  // Random v4 UUID (getRandomValues works outside secure contexts, randomUUID doesn't).
  function newId() {
    const b = crypto.getRandomValues(new Uint8Array(16));
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    const h = [...b].map((x) => x.toString(16).padStart(2, "0")).join("");
    return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
  }

  function uniqueName(base, list = cols) {
    const names = new Set(list.map((c) => c.name.toLowerCase()));
    if (!names.has(base.toLowerCase())) return base;
    for (let i = 2; ; i++) if (!names.has(`${base} ${i}`.toLowerCase())) return `${base} ${i}`;
  }

  // ---- loading + beatmap info ----

  async function load() {
    setStatus("Loading collections…");
    try {
      const list = await call("collections");
      cols = list.map((c) => ({ id: c.id, name: c.name, hashes: c.hashes })).sort(byName);
      saved = new Map(cols.map((c) => [c.id, { name: c.name, hashes: c.hashes }]));
      undoStack = []; redoStack = [];
      if (!cols.some((c) => c.id === selId)) { selId = cols[0] ? cols[0].id : null; sel = new Set(selId ? [selId] : []); }
      loaded = true;
      renderAll();
      setStatus(`Reading your beatmaps… (first time can take a few seconds with a big library)`);
      await lookup(cols.flatMap((c) => c.hashes));
      refreshQueue();
      setStatus(cols.length ? HINT : "No collections yet: press + to make one, or import a collection.db from osu!stable.");
    } catch (e) {
      loaded = false;
      cols = []; renderAll();
      setStatus(errMsg(e), "error");
    }
  }

  async function lookup(hashes) {
    const todo = uniq(hashes.filter((h) => !info.has(h)));
    for (let i = 0; i < todo.length; i += 5000) {
      const part = todo.slice(i, i + 5000);
      const found = await call("beatmapInfo", part);
      for (const h of part) info.set(h, found[h] || null);
    }
    if (todo.length) renderAll();
  }

  // ---- staged changes + undo ----

  function commit(next, msg, selectIds) {
    undoStack.push({ cols, sel: [...sel], selId });
    redoStack = [];
    cols = next.sort(byName);
    if (selectIds) { sel = new Set(selectIds); selId = selectIds[0] ?? null; mapSel.clear(); }
    setStatus(msg + " — unsaved, press Save (Ctrl+S) to write to osu!");
    renderAll();
    lookup(cols.flatMap((c) => c.hashes));
  }

  function step(from, to, word) {
    const s = from.pop();
    if (!s) return;
    to.push({ cols, sel: [...sel], selId });
    cols = s.cols; sel = new Set(s.sel); selId = s.selId;
    mapSel.clear();
    setStatus(word);
    renderAll();
  }
  const undo = () => step(undoStack, redoStack, "Undone.");
  const redo = () => step(redoStack, undoStack, "Redone.");

  const setHashes = (c, hashes) => ({ ...c, hashes });
  const replace = (c, next) => cols.map((x) => (x.id === c.id ? next : x));

  function addMaps(target, hashes, moveFrom = null) {
    const have = new Set(target.hashes);
    const add = uniq(hashes.filter((h) => !have.has(h)));
    let next = replace(target, setHashes(target, [...target.hashes, ...add]));
    if (moveFrom && moveFrom.id !== target.id) {
      const gone = new Set(hashes);
      next = next.map((x) => (x.id === moveFrom.id ? setHashes(x, x.hashes.filter((h) => !gone.has(h))) : x));
    }
    if (!add.length && !moveFrom) return setStatus(`Already in "${target.name}".`);
    commit(next, moveFrom ? `Moved ${plural(hashes.length, "map")} to "${target.name}"` : `Added ${plural(add.length, "map")} to "${target.name}"`);
  }

  function removeMaps(c, hashes) {
    if (!c || !hashes.length) return;
    const gone = new Set(hashes);
    mapSel.clear();
    commit(replace(c, setHashes(c, c.hashes.filter((h) => !gone.has(h)))), `Removed ${plural(gone.size, "map")} from "${c.name}"`);
  }

  function newCollection(name = "New collection", hashes = [], msg) {
    const c = { id: newId(), name: uniqueName(name), hashes: uniq(hashes) };
    commit([...cols, c], msg || `Created "${c.name}"`, [c.id]);
    return c;
  }

  // ---- collection operations (right-click menu) ----

  async function op(act) {
    const picked = selected();
    const first = current();
    if (!picked.length && act !== "export") return;
    const names = (list) => (list.length > 3 ? `${list.length} collections` : list.map((c) => c.name).join(" + "));
    switch (act) {
      case "rename": return startRename(first);
      case "duplicate": {
        const next = [...cols];
        for (const c of picked) next.push({ id: newId(), name: uniqueName(`${c.name} (copy)`, next), hashes: c.hashes });
        return commit(next, `Duplicated ${plural(picked.length, "collection")}`, next.slice(cols.length).map((c) => c.id));
      }
      case "merge":
        return newCollection(`Merged: ${names(picked)}`, picked.flatMap((c) => c.hashes), `Merged ${names(picked)} into a new collection`);
      case "intersect": {
        const sets = picked.map((c) => new Set(c.hashes));
        return newCollection(`Common: ${names(picked)}`, picked[0].hashes.filter((h) => sets.every((s) => s.has(h))), `Maps in all of ${names(picked)}`);
      }
      case "difference": {
        const others = new Set(picked.filter((c) => c !== first).flatMap((c) => c.hashes));
        return newCollection(`${first.name} minus others`, first.hashes.filter((h) => !others.has(h)), `"${first.name}" without maps from the other selected collections`);
      }
      case "inverse": {
        setStatus("Reading your beatmaps…");
        const all = await call("allHashes");
        const inSel = new Set(picked.flatMap((c) => c.hashes));
        return newCollection(`Not in ${names(picked)}`, all.filter((h) => !inSel.has(h)), `Installed maps not in ${names(picked)}`);
      }
      case "delete": {
        sel.clear(); selId = null; mapSel.clear();
        const gone = new Set(picked.map((c) => c.id));
        return commit(cols.filter((c) => !gone.has(c.id)), `Deleted ${picked.length === 1 ? `"${picked[0].name}"` : plural(picked.length, "collection")} (Ctrl+Z to undo)`);
      }
      case "export": return exportDb(picked.length ? picked : cols);
      case "listing": return saveListing(picked, false);
      case "missing": return saveListing(picked, true);
      case "download": return download(picked.flatMap((c) => c.hashes), picked);
    }
  }

  async function exportDb(list) {
    if (!list.length) return setStatus("Nothing to export.", "error");
    try {
      const file = list.length === 1 ? `${list[0].name.replace(/[\\/:*?"<>|]/g, "_")}.db` : "collection.db";
      const path = await call("exportCollectionDb", list.map((c) => ({ name: c.name, hashes: c.hashes })), file);
      if (path) setStatus(`Exported ${plural(list.length, "collection")} to ${path}`, "ok");
      return path;
    } catch (e) { setStatus(errMsg(e), "error"); }
  }

  const mapLine = (h) => {
    const b = info.get(h);
    if (!b) return `${h}  (not installed)`;
    return `${b.artist} - ${b.title} [${b.diff}] (${b.mapper})` + (b.mapId > 0 ? `  https://osu.ppy.sh/b/${b.mapId}` : "");
  };

  async function saveListing(list, missingOnly) {
    let text = "";
    for (const c of list) {
      const hs = missingOnly ? c.hashes.filter((h) => !info.get(h)) : c.hashes;
      if (missingOnly && !hs.length) continue;
      text += `${c.name}  (${plural(hs.length, missingOnly ? "missing map" : "map")})\n` + hs.map((h) => "  " + mapLine(h) + "\n").join("") + "\n";
    }
    if (!text) return setStatus("No missing maps in the selected collections.", "ok");
    try {
      const path = await call("saveText", missingOnly ? "missing maps.txt" : "collections.txt", text);
      if (path) setStatus(`Saved ${path}`, "ok");
    } catch (e) { setStatus(errMsg(e), "error"); }
  }

  // ---- importing collection.db files into your collections ----
  // Each collection from the file(s) gets a target: one of your collections,
  // "new" (a new collection with its name) or "skip".

  const imp = $("imp");
  let impItems = [];

  async function importDb() {
    try {
      const items = await call("importCollectionDb");
      if (items) openImport(items);
    } catch (e) { setStatus(errMsg(e), "error"); }
  }

  // Files dropped on the window: collection.db files are read and imported.
  async function importDropped(files, target = null) {
    const dbs = [...files].filter((f) => /\.db$/i.test(f.name));
    if (!dbs.length) return setStatus("Drop osu! collection.db files here to import them.", "error");
    try {
      const items = [];
      for (const f of dbs) {
        const url = await new Promise((ok, bad) => { const r = new FileReader(); r.onload = () => ok(r.result); r.onerror = () => bad(r.error); r.readAsDataURL(f); });
        items.push(...(await call("parseCollectionDb", f.name, url.slice(url.indexOf(",") + 1))));
      }
      openImport(items, target);
    } catch (e) { setStatus(errMsg(e), "error"); }
  }

  const defaultTarget = (name) => { const c = cols.find((x) => x.name.toLowerCase() === name.toLowerCase()); return c ? c.id : "new"; };

  function openImport(items, target = null) {
    if (!loaded) return setStatus("Collections aren't loaded yet.", "error");
    if (!items.length) return setStatus("There are no collections in it.", "error");
    impItems = items.map((it) => ({ file: it.file, name: it.name || "(no name)", hashes: uniq(it.hashes), target: target || defaultTarget(it.name || "") }));
    const all = $("imp-all");
    all.innerHTML = "";
    const opt = (box, value, text) => { const o = document.createElement("option"); o.value = value; o.textContent = text; box.append(o); };
    opt(all, "", "…");
    opt(all, "match", "Same name, else new");
    opt(all, "new", "A new collection each");
    for (const c of cols) opt(all, c.id, c.name);
    opt(all, "skip", "Skip");
    all.value = "";
    impRender();
    imp.showModal();
    lookup(impItems.flatMap((it) => it.hashes)).then(impRender);
  }

  // Maps each item adds, given the targets chosen above it (several items may share a target).
  function impPlan() {
    const have = new Map(cols.map((c) => [c.id, new Set(c.hashes)]));
    const newByName = new Map();
    return impItems.map((it) => {
      if (it.target === "skip") return 0;
      let set;
      if (it.target === "new") {
        const key = it.name.toLowerCase();
        if (!newByName.has(key)) newByName.set(key, new Set());
        set = newByName.get(key);
      } else set = have.get(it.target);
      let n = 0;
      for (const h of it.hashes) if (!set.has(h)) { set.add(h); n++; }
      return n;
    });
  }

  function impRender() {
    const box = $("imp-rows");
    box.innerHTML = "";
    const gains = impPlan();
    impItems.forEach((it, i) => {
      const row = document.createElement("div");
      row.className = "imp-row" + (it.target === "skip" ? " skip" : "");
      const what = document.createElement("div");
      what.className = "what";
      const name = document.createElement("div");
      name.textContent = it.name;
      name.title = it.name;
      const installed = it.hashes.filter((h) => info.get(h)).length;
      const known = it.hashes.every((h) => info.has(h));
      const small = document.createElement("small");
      small.textContent = `${plural(it.hashes.length, "map")}` + (known ? ` · ${installed} installed` : "") + ` · ${it.file}`;
      what.append(name, small);
      const arrow = document.createElement("span");
      arrow.className = "arrow";
      arrow.textContent = "→";
      const sel = document.createElement("select");
      const opt = (value, text) => { const o = document.createElement("option"); o.value = value; o.textContent = text; sel.append(o); };
      opt("new", `New collection "${it.name.length > 22 ? it.name.slice(0, 21) + "…" : it.name}"`);
      for (const c of cols) opt(c.id, c.name);
      opt("skip", "Skip");
      sel.value = it.target;
      sel.addEventListener("change", () => { it.target = sel.value; $("imp-all").value = ""; impRender(); });
      const gain = document.createElement("span");
      gain.className = "gain";
      gain.textContent = it.target === "skip" ? "" : gains[i] ? `+${gains[i]}` : "nothing new";
      if (!gains[i] && it.target !== "skip") gain.style.color = "var(--faint)";
      row.append(what, arrow, sel, gain);
      box.append(row);
    });
    const total = gains.reduce((a, b) => a + b, 0);
    $("imp-sum").textContent = total ? `Adds ${plural(total, "map")}. You can still undo, and nothing is written until you Save.` : "Nothing new to add with these choices.";
    $("imp-ok").disabled = !total;
  }

  $("imp-all").addEventListener("change", (e) => {
    const v = e.target.value;
    if (!v) return;
    for (const it of impItems) it.target = v === "match" ? defaultTarget(it.name) : v;
    impRender();
  });
  $("imp-cancel").addEventListener("click", () => imp.close());
  $("imp-ok").addEventListener("click", () => {
    let next = [...cols], added = 0;
    const touched = new Set(), created = new Map();
    for (const it of impItems) {
      if (it.target === "skip") continue;
      let i;
      if (it.target === "new") {
        const key = it.name.toLowerCase();
        if (!created.has(key)) {
          const c = { id: newId(), name: uniqueName(it.name, next), hashes: [] };
          next.push(c);
          created.set(key, c.id);
        }
        i = next.findIndex((c) => c.id === created.get(key));
      } else i = next.findIndex((c) => c.id === it.target);
      if (i < 0) continue;
      const have = new Set(next[i].hashes);
      const extra = it.hashes.filter((h) => !have.has(h));
      if (!extra.length) continue;
      next[i] = setHashes(next[i], [...next[i].hashes, ...extra]);
      added += extra.length;
      touched.add(next[i].id);
    }
    imp.close();
    if (!added) return setStatus("Nothing new to import.", "ok");
    const names = next.filter((c) => touched.has(c.id)).map((c) => `"${c.name}"`);
    commit(next, `Imported ${plural(added, "map")} into ${names.length > 2 ? plural(names.length, "collection") : names.join(" and ")}`, [...touched]);
    if (oc.open) ocStatus(`Added ${plural(added, "map")}. Close this window and press Save to write them to osu!`, "ok"); // it covers the status bar
  });

  // ---- browsing osu!Collector (collector.rs) ----

  const oc = $("oc"), ocList = $("oc-list"), ocMaps = $("oc-maps"), ocQuery = $("oc-query");
  const OC_PREVIEW = 20000; // above this, map details get too big to show
  let ocItems = [], ocNext = null, ocSel = new Set(), ocCur = null;
  let ocSeq = 0, ocPrevSeq = 0, ocTimer = null, ocPrevTimer = null, ocBusy = false;
  const ocCache = new Map(); // id → [beatmap…], so going back doesn't ask the site again

  function ocStatus(msg, cls) { $("oc-status").textContent = msg; $("oc-status").className = cls || ""; }

  function openBrowse() {
    if (busy || renaming) return;
    oc.showModal();
    ocQuery.focus();
    if (!ocItems.length) ocLoad();
  }

  // First page of the chosen list / search, or (more) the next page.
  async function ocLoad(more = false) {
    const seq = ++ocSeq;
    const cursor = more ? ocNext : null;
    if (!more) { ocItems = []; ocNext = null; ocSel = new Set(); ocShow(null); ocRender("Loading…"); }
    else $("oc-more").disabled = true;
    ocStatus("Asking osu!Collector…");
    try {
      const res = await call("collector.list", $("oc-kind").value, ocQuery.value, cursor);
      if (seq !== ocSeq) return;
      const have = new Set(ocItems.map((c) => c.id));
      ocItems = [...ocItems, ...res.collections.filter((c) => !have.has(c.id))];
      ocNext = res.next;
      ocRender("No collections found.");
      ocStatus(ocItems.length ? "Click a collection to see its maps · Ctrl+click picks several" : "");
      if (!more && ocItems.length === 1) ocPick(ocItems[0].id);
    } catch (e) {
      if (seq !== ocSeq) return;
      ocRender("");
      ocStatus(errMsg(e), "error");
    }
  }

  function ocRender(emptyText) {
    ocList.innerHTML = "";
    if (!ocItems.length) {
      const empty = document.createElement("div");
      empty.className = "empty";
      empty.textContent = emptyText;
      ocList.append(empty);
      return;
    }
    for (const c of ocItems) {
      const row = document.createElement("div");
      row.className = "oc-item" + (ocSel.has(c.id) ? " selected" : "");
      row.dataset.id = c.id;
      const name = document.createElement("div");
      name.textContent = name.title = c.name || "(no name)";
      const small = document.createElement("small");
      small.textContent = `${plural(c.maps, "map")} · ♥ ${c.favs} · ${c.by}`;
      row.append(name, small);
      row.addEventListener("mousedown", (e) => { if (e.button === 0) ocPick(c.id, e.ctrlKey || e.metaKey); });
      ocList.append(row);
    }
    if (ocNext !== null) {
      const btn = document.createElement("button");
      btn.id = "oc-more";
      btn.className = "btn";
      btn.textContent = "Load more";
      btn.addEventListener("click", () => ocLoad(true));
      ocList.append(btn);
    }
  }

  function ocPick(id, toggle = false) {
    if (toggle && ocSel.has(id)) ocSel.delete(id);
    else if (toggle) ocSel.add(id);
    else ocSel = new Set([id]);
    for (const row of ocList.children) if (row.dataset.id) row.classList.toggle("selected", ocSel.has(+row.dataset.id));
    ocShow(ocItems.find((c) => c.id === (ocSel.has(id) ? id : [...ocSel].pop())) || null);
  }

  function ocButtons() {
    const n = ocSel.size;
    $("oc-page").disabled = n !== 1;
    $("oc-save").disabled = $("oc-add").disabled = !n || ocBusy;
    $("oc-add").textContent = n > 1 ? `Add ${n} to my collections…` : "Add to my collections…";
  }

  function ocMessage(text) {
    virtual(ocMaps, [], () => null);
    const div = document.createElement("div");
    div.className = "empty";
    div.textContent = text;
    ocMaps.append(div);
  }

  function ocSub(c, maps, extra = "") {
    $("oc-sub").textContent = c ? `by ${c.by} · ${plural(maps, "map")}${extra}` + (c.updated ? ` · updated ${new Date(c.updated * 1000).toLocaleDateString()}` : "") : "";
  }

  // Right side: the collection and its maps.
  function ocShow(c) {
    ocButtons();
    if (c && c === ocCur) return;
    ocCur = c;
    const seq = ++ocPrevSeq;
    clearTimeout(ocPrevTimer);
    $("oc-title").textContent = $("oc-title").title = c ? c.name || "(no name)" : "";
    ocSub(c, c ? c.maps : 0);
    $("oc-desc").textContent = c ? c.desc : "";
    ocMaps.scrollTop = 0;
    if (!c) return ocMessage("Pick a collection to see its maps.");
    if (ocCache.has(c.id)) return ocDraw(c, ocCache.get(c.id));
    if (c.maps > OC_PREVIEW) return ocMessage("This collection is too big to show its maps here. You can still add or save it.");
    ocMessage("Loading maps…");
    // Wait a moment, so arrowing through the list doesn't request every collection.
    ocPrevTimer = setTimeout(async () => {
      try {
        const maps = await call("collector.maps", c.id);
        const key = (b) => `${b.artist}\u0000${b.title}`.toLowerCase();
        const keys = new Map(maps.map((b) => [b, key(b)]));
        const { compare } = new Intl.Collator();
        maps.sort((a, b) => compare(keys.get(a), keys.get(b)) || a.stars - b.stars);
        ocCache.set(c.id, maps);
        if (seq === ocPrevSeq) ocDraw(c, maps);
      } catch (e) {
        if (seq === ocPrevSeq) ocMessage(errMsg(e));
      }
    }, 300);
  }

  async function ocDraw(c, maps) {
    const none = new Set();
    ocSub(c, maps.length); // the count in the site's list can be out of date
    virtual(ocMaps, maps.map((b) => ({ h: b.md5, b })), (r) => mapRow(r, none));
    if (!loaded) return;
    try { await lookup(maps.map((b) => b.md5)); } catch { return; } // osu! is running
    if (ocCur !== c) return;
    ocSub(c, maps.length, ` (${maps.filter((b) => info.get(b.md5)).length} installed)`);
  }

  // Downloads the picked collections → [{file, name, hashes}], as from a collection.db.
  async function ocFetch() {
    const picked = ocItems.filter((c) => ocSel.has(c.id));
    const items = [];
    ocBusy = true;
    ocButtons();
    try {
      for (const c of picked) {
        ocStatus(`Downloading "${c.name}"…` + (c.maps > OC_PREVIEW ? " (very big: the site needs a moment)" : ""));
        items.push({ file: `osu!Collector, by ${c.by}`, name: c.name, hashes: await call("collector.hashes", c.id) });
      }
      ocStatus("");
      return items;
    } catch (e) {
      ocStatus(errMsg(e), "error");
      return null;
    } finally {
      ocBusy = false;
      ocButtons();
    }
  }

  async function ocAdd() {
    if (!loaded) return ocStatus("Your collections aren't loaded. Close osu!, then press the reload button at the top.", "error");
    const items = await ocFetch();
    if (items && oc.open) openImport(items);
  }

  async function ocSave() {
    const items = await ocFetch();
    if (items && (await exportDb(items)) !== null) ocStatus($("status").textContent, $("status").className);
  }

  $("c-browse").addEventListener("click", openBrowse);
  $("oc-close").addEventListener("click", () => oc.close());
  $("oc-add").addEventListener("click", ocAdd);
  $("oc-save").addEventListener("click", ocSave);
  $("oc-page").addEventListener("click", () => call("openCollectorPage", [...ocSel][0]).catch((e) => ocStatus(errMsg(e), "error")));
  $("oc-kind").addEventListener("change", () => { clearTimeout(ocTimer); ocQuery.value = ""; ocLoad(); });
  ocQuery.addEventListener("input", () => { clearTimeout(ocTimer); ocTimer = setTimeout(ocLoad, 500); });
  ocQuery.addEventListener("keydown", (e) => {
    if (e.key === "Enter") { clearTimeout(ocTimer); ocLoad(); }
    else if (e.key === "ArrowDown") { e.preventDefault(); ocList.focus(); }
  });
  ocList.addEventListener("keydown", (e) => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    e.preventDefault();
    if (!ocItems.length) return;
    const i = ocItems.findIndex((c) => c === ocCur) + (e.key === "ArrowDown" ? 1 : -1);
    const c = ocItems[Math.max(0, Math.min(ocItems.length - 1, i))];
    ocPick(c.id);
    ocList.querySelector(`[data-id="${c.id}"]`).scrollIntoView({ block: "nearest" });
  });

  // Drop collection.db files on a collection (preset target) or on the list.
  listEl.addEventListener("dragover", (e) => {
    if (!e.dataTransfer.types.includes("Files")) return;
    e.preventDefault();
    listEl.classList.add("file-drop");
  });
  listEl.addEventListener("dragleave", (e) => { if (e.target === listEl) listEl.classList.remove("file-drop"); });
  listEl.addEventListener("drop", (e) => {
    listEl.classList.remove("file-drop");
    for (const r of listEl.querySelectorAll(".drop-target")) r.classList.remove("drop-target");
    if (!e.dataTransfer.files.length) return;
    e.preventDefault();
    const row = e.target.closest(".row");
    importDropped(e.dataTransfer.files, row ? row.dataset.id : null);
  });

  // ---- downloading missing maps (download.rs, in the background) ----

  let dl = null; // {total} while a download runs

  async function download(hashes, from = null) {
    if (dl) return call("cancelDownload");
    const todo = uniq(hashes.filter((h) => info.get(h) === null));
    if (!todo.length) return setStatus("No missing maps to download.", "ok");
    // Bulk: say how much before starting.
    if (from && from.length > 1 && !confirm(`Download ${plural(todo.length, "missing map")} from ${plural(from.filter((c) => c.hashes.some((h) => info.get(h) === null)).length, "collection")}?\n\nThey come from the catboy.best mirror. If osu! is open they're imported as they arrive; otherwise press Import afterwards. This can take a while and use several GB; you can cancel at any time.`)) return;
    try {
      await call("downloadMaps", todo);
      dl = { total: todo.length };
      setStatus(`Looking up ${plural(todo.length, "missing map")}…`);
      renderDl();
    } catch (e) { setStatus(errMsg(e), "error"); }
  }

  window.__dlEvent = (ev) => {
    if (ev.kind === "progress") { if (dl) setStatus(ev.text); return; }
    dl = null;
    renderDl();
    const parts = [];
    if (ev.downloaded) parts.push(`Downloaded ${plural(ev.downloaded, "beatmap set")}`);
    if (ev.notFound.length) parts.push(`${ev.notFound.length} not on the mirror (map updated or deleted)`);
    if (ev.failed.length) parts.push(`${ev.failed.length} failed (${ev.failed[0].error})`);
    if (ev.cancelled) parts.push("cancelled");
    let msg = parts.join(" · ") || "Nothing downloaded";
    if (ev.sent) msg += `. ${plural(ev.sent, "set")} passed to the open osu!`;
    if (ev.queued) msg += `. ${ev.queued} waiting for Import`;
    setStatus(msg, ev.failed.length || !ev.downloaded ? "error" : "ok");
    refreshQueue();
  };

  // Downloads wait in a folder until imported; osu! is never started without asking.
  let queue = 0;
  async function refreshQueue() {
    try { queue = await call("downloadQueue"); } catch { queue = 0; }
    renderDl();
  }
  async function importQueue() {
    if (!queue || dl) return;
    try {
      const n = await call("importDownloads");
      setStatus(n ? `Sent ${plural(n, "beatmap set")} to osu! (it starts if it isn't open). Close osu! when it's done to see them here.`
                  : "Opened the downloads folder: drag the .osz files into osu! to import them.", "ok");
    } catch (e) { setStatus(errMsg(e), "error"); }
    refreshQueue();
  }

  function renderDl() {
    const c = current(), btn = $("c-dl");
    const missing = c ? c.hashes.filter((h) => info.get(h) === null).length : 0;
    btn.style.display = dl || missing ? "" : "none";
    const imp = $("c-imp-dl");
    imp.style.display = queue && !dl ? "" : "none";
    imp.textContent = `Import ${queue}`;
    imp.title = `Send ${plural(queue, "downloaded beatmap set")} to osu! (starts osu! if it isn't open)`;
    const all = uniq(cols.flatMap((x) => x.hashes).filter((h) => info.get(h) === null)).length;
    $("c-dl-all").disabled = !!dl || !all;
    $("c-dl-all").title = all ? `Download all ${plural(all, "missing map")} from every collection` : "No missing maps in any collection";
    btn.textContent = dl ? "Cancel download" : `Download ${missing}`;
    btn.title = dl ? "Stop downloading" : `Download the ${plural(missing, "map")} you don't have from a beatmap mirror (catboy.best) and import them into osu!`;
  }

  // Maps imported by osu! in the meantime: check again when the window gets focus.
  let rechecking = false;
  async function recheckMissing() {
    const gone = [...info].filter(([, b]) => b === null).map(([h]) => h);
    if (!loaded || rechecking || !gone.length) return;
    rechecking = true;
    try {
      const found = await call("beatmapInfo", gone);
      const n = gone.filter((h) => found[h]).length;
      for (const h of gone) if (found[h]) info.set(h, found[h]);
      if (n) { renderAll(); if (!dl) setStatus(`${plural(n, "missing map")} now installed.`, "ok"); }
    } catch {} // osu! still running: try again next time
    rechecking = false;
  }
  addEventListener("focus", () => { recheckMissing(); refreshQueue(); });

  async function save() {
    const ch = changes();
    if (!ch.length || busy || renaming) return;
    busy = true;
    setStatus(`Saving ${plural(ch.length, "collection")}…`);
    try {
      const res = await call("saveCollections", ch);
      saved = new Map(cols.map((c) => [c.id, { name: c.name, hashes: c.hashes }]));
      setStatus(`Saved ${plural(res.changed, "collection")}.  (backup: ${res.backup})`, "ok");
    } catch (e) { setStatus(errMsg(e), "error"); }
    busy = false;
    renderAll();
  }

  // ---- rendering ----

  function renderAll() {
    renderCollections();
    renderMaps();
    const n = changes().length;
    $("c-undo").disabled = !undoStack.length;
    $("c-redo").disabled = !redoStack.length;
    $("c-save").disabled = !n;
    $("c-save").textContent = n ? `Save ${n}` : "Save";
    if (isColl()) countEl.textContent = `${plural(cols.length, "collection")} · ${uniq(cols.flatMap((c) => c.hashes)).length} maps`;
  }

  function renderCollections() {
    const q = $("c-filter").value.trim().toLowerCase();
    listEl.innerHTML = "";
    const vis = cols.filter((c) => c.name.toLowerCase().includes(q));
    if (!vis.length) {
      listEl.innerHTML = `<div class="empty">${!loaded ? "" : cols.length ? "No collections match." : "No collections yet."}</div>`;
      return;
    }
    for (const c of vis) {
      const row = document.createElement("div");
      row.className = "row" + (sel.has(c.id) ? " selected" : "") + (isDirty(c) ? " dirty" : "");
      row.dataset.id = c.id;
      const name = document.createElement("div");
      name.className = "name";
      name.textContent = c.name;
      name.title = c.name;
      const missing = c.hashes.filter((h) => info.get(h) === null).length;
      const miss = document.createElement("span");
      miss.className = "missing";
      if (missing) { miss.textContent = `${missing} missing`; miss.title = `${plural(missing, "map")} in this collection aren't installed`; }
      const count = document.createElement("span");
      count.className = "count";
      count.textContent = c.hashes.length;
      row.append(name, miss, count);
      row.addEventListener("mousedown", (e) => {
        if (e.button !== 0 && sel.has(c.id)) return;
        selectColl(c.id, e.ctrlKey || e.metaKey, e.shiftKey, vis);
      });
      name.addEventListener("dblclick", () => startRename(c));
      row.addEventListener("contextmenu", async (e) => {
        e.preventDefault();
        if (renaming) return;
        if (!sel.has(c.id)) selectColl(c.id);
        else if (selId !== c.id) { selId = c.id; renderMaps(); }
        const menu = $("c-menu");
        const many = sel.size > 1;
        for (const act of ["merge", "intersect", "difference"]) menu.querySelector(`[data-act="${act}"]`).classList.toggle("off", !many);
        menu.querySelector('[data-act="difference"]').textContent = `Difference: "${c.name.length > 24 ? c.name.slice(0, 23) + "…" : c.name}" minus the others`;
        menu.querySelector('[data-act="rename"]').classList.toggle("off", many);
        const selMissing = uniq(selected().flatMap((x) => x.hashes).filter((h) => info.get(h) === null)).length;
        menu.querySelector('[data-act="download"]').classList.toggle("off", !!dl || !selMissing);
        menu.querySelector('[data-act="download"]').textContent = selMissing ? `Download ${plural(selMissing, "missing map")}` : "Download missing maps";
        const act = await contextMenu(e.clientX, e.clientY, menu);
        if (act) op(act);
      });
      // Maps dragged from the right pane: copy, or move with Shift.
      row.addEventListener("dragover", (e) => {
        const isFile = e.dataTransfer.types.includes("Files");
        if (!isFile && !e.dataTransfer.types.includes("application/x-osu-maps")) return;
        e.preventDefault();
        e.dataTransfer.dropEffect = !isFile && e.shiftKey ? "move" : "copy";
        row.classList.add("drop-target");
      });
      row.addEventListener("dragleave", () => row.classList.remove("drop-target"));
      row.addEventListener("drop", (e) => {
        row.classList.remove("drop-target");
        const data = e.dataTransfer.getData("application/x-osu-maps");
        if (!data) return;
        e.preventDefault();
        const { from, hashes } = JSON.parse(data);
        const target = cols.find((x) => x.id === c.id);
        addMaps(target, hashes, e.shiftKey ? cols.find((x) => x.id === from) : null);
      });
      listEl.append(row);
    }
  }

  function selectColl(id, toggle = false, range = false, vis = null) {
    if (renaming) return;
    if (range && selId && vis) {
      const a = vis.findIndex((c) => c.id === selId), b = vis.findIndex((c) => c.id === id);
      const [lo, hi] = a < b ? [a, b] : [b, a];
      sel = new Set(vis.slice(lo, hi + 1).map((c) => c.id));
    } else if (toggle) {
      sel.has(id) ? sel.delete(id) : sel.add(id);
      selId = sel.has(id) ? id : [...sel].pop() ?? null;
    } else {
      sel = new Set([id]);
      selId = id;
    }
    mapSel.clear();
    if (sel.size > 1) setStatus(`${sel.size} collections selected — right-click to merge, intersect, export…`);
    // Only toggle classes: re-creating the rows here would swallow the double-click that renames.
    for (const row of listEl.children) if (row.dataset.id) row.classList.toggle("selected", sel.has(row.dataset.id));
    mapsEl.scrollTop = 0;
    renderMaps();
  }

  function startRename(c) {
    if (!c || renaming) return;
    const row = [...listEl.children].find((r) => r.dataset.id === c.id);
    if (!row) return;
    renaming = true;
    const input = document.createElement("input");
    input.className = "editor";
    input.value = c.name;
    input.spellcheck = false;
    row.querySelector(".name").replaceWith(input);
    input.focus();
    input.select();
    let done = false;
    const finish = (ok) => {
      if (done) return;
      done = true;
      renaming = false;
      const v = input.value.trim();
      if (ok && v && v !== c.name) commit(replace(c, { ...c, name: v }), `Renamed to "${v}"`);
      else renderAll();
      listEl.focus();
    };
    input.addEventListener("keydown", (e) => {
      if (e.key === "Enter") finish(true);
      else if (e.key === "Escape") finish(false);
      e.stopPropagation();
    });
    input.addEventListener("blur", () => finish(true));
  }

  // Installed maps sorted by artist / title / stars; missing ones after them.
  function mapRows(c, q, missingOnly) {
    const words = q.toLowerCase().split(/\s+/).filter(Boolean);
    const rows = [];
    for (const h of c.hashes) {
      const b = info.get(h);
      if (missingOnly && b !== null) continue;
      if (words.length) {
        const hay = (b ? `${b.artist} ${b.title} ${b.diff} ${b.mapper} ${b.mode} ${b.status}` : "").toLowerCase() + " " + h;
        if (!words.every((w) => hay.includes(w))) continue;
      }
      rows.push({ h, b });
    }
    const key = (r) => (r.b ? `0${r.b.artist}\u0000${r.b.title}` : `1${r.h}`).toLowerCase();
    return rows.sort((x, y) => key(x).localeCompare(key(y)) || (x.b && y.b ? x.b.stars - y.b.stars : 0));
  }

  function mapRow(r, selectedSet) {
    const row = document.createElement("div");
    row.className = "row" + (selectedSet.has(r.h) ? " selected" : "") + (r.b ? "" : r.b === null ? " gone" : "");
    row.dataset.h = r.h;
    const cell = (cls, text, title) => {
      const s = document.createElement("span");
      s.className = cls;
      s.textContent = text;
      if (title) s.title = title;
      row.append(s);
      return s;
    };
    if (r.b) {
      const t = cell("c-title", "");
      const b = document.createElement("b");
      b.textContent = `${r.b.artist} - ${r.b.title} `;
      const i = document.createElement("i");
      i.textContent = `[${r.b.diff}]`;
      t.append(b, i);
      t.title = `${r.b.artist} - ${r.b.title} [${r.b.diff}]`;
      cell("c-mapper", r.b.mapper, r.b.mapper);
      cell("c-stars", r.b.stars > 0 ? r.b.stars.toFixed(2) : "");
      cell("c-mode", { osu: "osu!", taiko: "taiko", fruits: "catch", mania: "mania" }[r.b.mode] || r.b.mode);
      cell("c-status", r.b.status === "unknown" ? "" : r.b.status);
    } else {
      cell("c-title", r.h, r.b === null ? "This beatmap isn't installed in osu!lazer (MD5 hash shown)" : "");
      cell("c-mapper", ""); cell("c-stars", ""); cell("c-mode", "");
      cell("c-status", r.b === null ? "missing" : "…");
    }
    return row;
  }

  // Fixed-height rows; only the visible slice is in the DOM.
  function virtual(el, rows, make) {
    el._rows = rows;
    el._make = make;
    drawVirtual(el);
  }
  function drawVirtual(el) {
    const rows = el._rows || [];
    el.innerHTML = "";
    const pad = document.createElement("div");
    pad.style.height = rows.length * ROW + 8 + "px";
    el.append(pad);
    const first = Math.max(0, Math.floor(el.scrollTop / ROW) - 8);
    const last = Math.min(rows.length, first + Math.ceil(el.clientHeight / ROW) + 16);
    for (let i = first; i < last; i++) {
      const row = el._make(rows[i], i);
      row.style.top = i * ROW + 4 + "px";
      el.append(row);
    }
  }
  for (const el of [mapsEl, $("am-list"), $("oc-maps")]) el.addEventListener("scroll", () => drawVirtual(el));
  addEventListener("resize", () => { if (isColl()) { drawVirtual(mapsEl); drawVirtual($("am-list")); if (oc.open && ocMaps._rows?.length) drawVirtual(ocMaps); } });

  let shownMaps = [];
  function renderMaps() {
    const c = current();
    renderDl();
    $("c-add").disabled = !c;
    if (!c) {
      $("c-title").textContent = loaded && cols.length ? "No collection selected" : "";
      $("c-sub").textContent = "";
      shownMaps = [];
      virtual(mapsEl, [], () => null);
      return;
    }
    $("c-title").textContent = c.name;
    const missing = c.hashes.filter((h) => info.get(h) === null).length;
    $("c-sub").textContent = plural(c.hashes.length, "map") + (missing ? ` · ${missing} not installed` : "") + (sel.size > 1 ? ` · ${sel.size} collections selected` : "");
    shownMaps = mapRows(c, $("m-filter").value, $("c-missing").checked);
    if (!shownMaps.length) {
      virtual(mapsEl, [], () => null);
      const empty = document.createElement("div");
      empty.className = "empty";
      empty.textContent = c.hashes.length ? "No maps match." : "This collection is empty. Use “Add beatmaps…” (Ctrl+F), or drag maps here from another collection.";
      mapsEl.append(empty);
      return;
    }
    virtual(mapsEl, shownMaps, (r, i) => {
      const row = mapRow(r, mapSel);
      row.draggable = true;
      row.addEventListener("mousedown", (e) => {
        if (e.button !== 0 && mapSel.has(r.h)) return;
        pickMap(shownMaps, i, e, mapSel, () => markSel(mapsEl, mapSel));
      });
      row.addEventListener("dragstart", (e) => {
        if (!mapSel.has(r.h)) { mapSel = new Set([r.h]); }
        e.dataTransfer.setData("application/x-osu-maps", JSON.stringify({ from: c.id, hashes: [...mapSel] }));
        e.dataTransfer.effectAllowed = "copyMove";
      });
      row.addEventListener("contextmenu", async (e) => {
        e.preventDefault();
        if (!mapSel.has(r.h)) { mapSel = new Set([r.h]); renderMaps(); }
        const menu = $("m-menu");
        const one = mapSel.size === 1 && r.b;
        menu.querySelector('[data-act="page"]').classList.toggle("off", !(one && r.b.setId > 0));
        menu.querySelector('[data-act="copy"]').classList.toggle("off", !one);
        const gone = [...mapSel].filter((h) => info.get(h) === null);
        const dlItem = menu.querySelector('[data-act="download"]');
        dlItem.classList.toggle("off", !gone.length || !!dl);
        dlItem.textContent = gone.length > 1 ? `Download ${gone.length} missing maps` : "Download";
        menu.querySelector('[data-act="remove"]').textContent = mapSel.size > 1 ? `Remove ${mapSel.size} maps from collection` : "Remove from collection";
        const act = await contextMenu(e.clientX, e.clientY, menu);
        if (act === "remove") removeMaps(current(), [...mapSel]);
        else if (act === "download") download([...mapSel]);
        else if (act === "page") call("openBeatmapPage", r.b.setId, r.b.mapId).catch((err) => setStatus(errMsg(err), "error"));
        else if (act === "copy") {
          navigator.clipboard.writeText(`${r.b.artist} - ${r.b.title} [${r.b.diff}]`).then(() => setStatus("Copied."), () => setStatus("Couldn't copy.", "error"));
        }
      });
      return row;
    });
  }

  // Re-rendering on mousedown would replace the row and break double-click and dragging.
  function markSel(el, set) {
    for (const row of el.children) if (row.dataset.h) row.classList.toggle("selected", set.has(row.dataset.h));
  }

  // Click / Ctrl+click / Shift+click selection over a list of {h} rows.
  function pickMap(rows, i, e, set, redraw) {
    const h = rows[i].h;
    if (e.shiftKey && mapAnchor !== null) {
      const a = rows.findIndex((r) => r.h === mapAnchor);
      const [lo, hi] = a < i ? [a, i] : [i, a];
      if (!(e.ctrlKey || e.metaKey)) set.clear();
      for (const r of rows.slice(Math.max(lo, 0), hi + 1)) set.add(r.h);
    } else if (e.ctrlKey || e.metaKey) {
      set.has(h) ? set.delete(h) : set.add(h);
      mapAnchor = h;
    } else {
      if (!set.has(h) || set.size > 1) { set.clear(); set.add(h); }
      mapAnchor = h;
    }
    redraw();
  }

  // ---- "Add beatmaps" dialog: search installed maps ----

  const am = $("add-maps"), amList = $("am-list"), amQuery = $("am-query");
  let amRows = [], amSel = new Set(), amAll = null, amTimer = null, amSeq = 0;

  function openAdd() {
    const c = current();
    if (!c || busy || renaming) return;
    $("am-title").textContent = `Add to "${c.name}"`;
    amSel = new Set();
    am.showModal();
    amQuery.focus();
    amQuery.select();
    amSearch();
  }

  async function amSearch() {
    const seq = ++amSeq;
    $("am-status").textContent = "Searching…";
    $("am-status").className = "sp-foot";
    try {
      const res = await call("searchBeatmaps", amQuery.value, 2000);
      if (seq !== amSeq) return;
      for (const b of res.maps) info.set(b.md5, b);
      amRows = res.maps.map((b) => ({ h: b.md5, b }));
      amAll = res.all;
      amRender();
      const shown = res.total > res.maps.length ? ` (showing the first ${res.maps.length})` : "";
      $("am-status").textContent = `${plural(res.total, "map")} found${shown} · click, Ctrl+click or Shift+click to pick · double-click adds one · filters: stars>5 mode=taiko status=ranked`;
    } catch (e) {
      $("am-status").textContent = errMsg(e);
      $("am-status").className = "sp-foot error";
    }
  }

  function amRender() {
    const c = current();
    const have = new Set(c ? c.hashes : []);
    virtual(amList, amRows, (r, i) => {
      const row = mapRow(r, amSel);
      if (have.has(r.h)) { row.classList.add("in"); row.title = "Already in this collection"; }
      row.addEventListener("mousedown", (e) => pickMap(amRows, i, e, amSel, () => { markSel(amList, amSel); amButtons(); }));
      row.addEventListener("dblclick", () => { amSel = new Set([r.h]); amAdd([r.h]); });
      return row;
    });
    amButtons();
  }

  function amButtons() {
    const c = current();
    const have = new Set(c ? c.hashes : []);
    const n = [...amSel].filter((h) => !have.has(h)).length;
    $("am-add").disabled = !n;
    $("am-add").textContent = n ? `Add ${n}` : "Add";
    $("am-all").disabled = !amAll || !amAll.length;
    $("am-all").title = amAll ? "Add every map that matches the search" : "Too many results: narrow the search first";
  }

  function amAdd(hashes) {
    const c = current();
    if (!c || !hashes.length) return;
    addMaps(c, hashes);
    amSel = new Set();
    amRender();
  }

  amQuery.addEventListener("input", () => { clearTimeout(amTimer); amTimer = setTimeout(amSearch, 200); });
  amQuery.addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown") { e.preventDefault(); amList.focus(); }
    e.stopPropagation();
  });
  $("am-add").addEventListener("click", () => amAdd([...amSel]));
  $("am-all").addEventListener("click", () => amAll && amAdd(amAll));
  $("am-close").addEventListener("click", () => am.close());
  am.addEventListener("close", () => { mapsEl.focus(); });
  amList.addEventListener("keydown", (e) => {
    if (e.key === "Enter") { e.preventDefault(); amAdd([...amSel]); }
    else if (e.ctrlKey && e.key.toLowerCase() === "a") { e.preventDefault(); amSel = new Set(amRows.map((r) => r.h)); amRender(); }
  });

  // ---- view switch, toolbar, keyboard ----

  function show(coll) {
    if (renaming) return;
    document.body.classList.toggle("coll", coll);
    $("tab-skins").classList.toggle("on", !coll);
    $("tab-coll").classList.toggle("on", coll);
    if (coll) {
      if (!loaded && !loading) loading = load().finally(() => (loading = null));
      else { renderAll(); setStatus(HINT); }
      listEl.focus();
    } else {
      render(); // skins view (index.html)
      setStatus("Double-click or F2 to rename · Enter edits sprites · right-click for more · Del deletes");
    }
  }
  $("tab-skins").addEventListener("click", () => show(false));
  $("tab-coll").addEventListener("click", () => show(true));

  window.collRefresh = () => {
    if (window.collDirtyCount() && !confirm("Discard unsaved collection changes and reload from the database?")) return;
    info.clear();
    load();
  };
  // osu! folder changed: forget everything.
  window.collReset = () => { loaded = false; info.clear(); cols = []; saved = new Map(); if (isColl()) load(); };

  $("c-new").addEventListener("click", () => { const c = newCollection(); setTimeout(() => startRename(c)); });
  $("c-import").addEventListener("click", importDb);
  $("c-imp-dl").addEventListener("click", importQueue);
  $("c-dl-all").addEventListener("click", () => download(cols.flatMap((c) => c.hashes), cols));
  $("c-export").addEventListener("click", () => exportDb(selected().length > 1 ? selected() : cols));
  $("c-add").addEventListener("click", openAdd);
  $("c-dl").addEventListener("click", () => { const c = current(); if (dl) call("cancelDownload"); else if (c) download(c.hashes); });
  $("c-save").addEventListener("click", save);
  $("c-undo").addEventListener("click", undo);
  $("c-redo").addEventListener("click", redo);
  $("c-filter").addEventListener("input", renderCollections);
  $("m-filter").addEventListener("input", () => { mapsEl.scrollTop = 0; renderMaps(); });
  $("c-missing").addEventListener("change", () => { mapsEl.scrollTop = 0; renderMaps(); });
  for (const id of ["c-filter", "m-filter"]) $(id).addEventListener("keydown", (e) => { if (e.key === "Escape") { e.target.value = ""; e.target.dispatchEvent(new Event("input")); } });

  document.addEventListener("keydown", (e) => {
    if (!isColl() || renaming || busy || am.open || imp.open || oc.open) return;
    const k = e.key.toLowerCase();
    const inInput = document.activeElement.tagName === "INPUT";
    const inMaps = document.activeElement === mapsEl;
    if (e.ctrlKey && k === "s") { e.preventDefault(); save(); }
    else if (e.ctrlKey && !inInput && (k === "y" || (k === "z" && e.shiftKey))) { e.preventDefault(); redo(); }
    else if (e.ctrlKey && !inInput && k === "z") { e.preventDefault(); undo(); }
    else if (e.ctrlKey && k === "n") { e.preventDefault(); $("c-new").click(); }
    else if (e.ctrlKey && k === "f") { e.preventDefault(); openAdd(); }
    else if (e.ctrlKey && k === "b") { e.preventDefault(); openBrowse(); }
    else if (inInput) return;
    else if (e.ctrlKey && k === "a" && inMaps) { e.preventDefault(); mapSel = new Set(shownMaps.map((r) => r.h)); renderMaps(); }
    else if (e.key === "F2") { e.preventDefault(); startRename(current()); }
    else if (e.key === "Delete") {
      e.preventDefault();
      if (inMaps) removeMaps(current(), [...mapSel]);
      else if (sel.size) op("delete");
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const d = e.key === "ArrowDown" ? 1 : -1;
      if (inMaps) {
        if (!shownMaps.length) return;
        let i = shownMaps.findIndex((r) => r.h === mapAnchor) + d;
        i = Math.max(0, Math.min(shownMaps.length - 1, i));
        mapSel = new Set([shownMaps[i].h]);
        mapAnchor = shownMaps[i].h;
        if (i * ROW < mapsEl.scrollTop) mapsEl.scrollTop = i * ROW;
        else if ((i + 1) * ROW + 8 > mapsEl.scrollTop + mapsEl.clientHeight) mapsEl.scrollTop = (i + 1) * ROW + 8 - mapsEl.clientHeight;
        renderMaps();
      } else {
        const q = $("c-filter").value.trim().toLowerCase();
        const vis = cols.filter((c) => c.name.toLowerCase().includes(q));
        if (!vis.length) return;
        let i = vis.findIndex((c) => c.id === selId) + d;
        selectColl(vis[Math.max(0, Math.min(vis.length - 1, i))].id);
        const row = [...listEl.children].find((r) => r.dataset.id === selId);
        if (row) row.scrollIntoView({ block: "nearest" });
      }
    } else if (e.key === "ArrowRight" && document.activeElement === listEl) { mapsEl.focus(); }
    else if (e.key === "ArrowLeft" && inMaps) { listEl.focus(); }
  });

  addEventListener("beforeunload", (e) => { if (window.collDirtyCount()) e.returnValue = false; });
})();
