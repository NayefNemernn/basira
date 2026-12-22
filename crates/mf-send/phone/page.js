// The phone page: unlocks the files from the computer and lets the user look at and save them.
// The key is after "#" in the link, which the browser never sends. Names are only ever shown
// as text, never read as HTML.
(function () {
  "use strict";
  var W = (navigator.language || "en").toLowerCase().indexOf("ar") === 0 ? WORDS.ar : WORDS.en;
  if (W === WORDS.ar) { document.documentElement.lang = "ar"; document.documentElement.dir = "rtl"; }
  var LIST = 1, PREVIEW = 2, FILE = 3, AT_ONCE = 60, TOO_LARGE = 500 * 1000 * 1000;
  var token = location.pathname.split("/")[1] || "";
  var key = fromBase64url(location.hash.slice(1));
  var main = document.getElementById("main");
  var files = [], shown = 0, endsAt = 0, gridEl = null, moreEl = null, timerEl = null, stopped = false;

  function fromBase64url(t) {
    var abc = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    var out = [], bits = 0, n = 0;
    for (var i = 0; i < t.length; i++) {
      var v = abc.indexOf(t[i]);
      if (v < 0) return null;
      n = (n << 6) | v; bits += 6;
      if (bits >= 8) { bits -= 8; out.push((n >> bits) & 255); }
    }
    return out.length === 32 ? new Uint8Array(out) : null;
  }

  // The 12-byte place of a piece: what, the file's number, the piece's number.
  function place(what, number, piece) {
    var p = new Uint8Array(12);
    p[0] = what;
    p[1] = (number >>> 24) & 255; p[2] = (number >>> 16) & 255; p[3] = (number >>> 8) & 255; p[4] = number & 255;
    for (var i = 11; i >= 5; i--) { p[i] = piece % 256; piece = Math.floor(piece / 256); }
    return p;
  }
  function unlock(what, number, piece, last, locked) {
    var p = place(what, number, piece);
    var extra = new Uint8Array(13);
    extra.set(p); extra[12] = last ? 1 : 0;
    return nobleCiphers.chacha20poly1305(key, p, extra).decrypt(locked);
  }
  window.basiraUnlock = unlock;

  function el(tag, cls, text) {
    var e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text !== undefined) e.textContent = text;
    return e;
  }
  function button(text, then) {
    var b = el("button", "btn", text);
    b.addEventListener("click", then);
    return b;
  }
  function say(text, retry) {
    stopped = true;
    main.textContent = "";
    var box = el("div", "message");
    box.appendChild(el("p", "", text));
    if (retry) box.appendChild(button(W.tryAgain, function () { location.reload(); }));
    main.appendChild(box);
  }

  function Failure(kind) { this.kind = kind; }
  // Gets one locked answer. Throws Failure("lost"), ("over"), ("gone") or ("other").
  function get(path) {
    return fetch("/" + token + path, { cache: "no-store", credentials: "same-origin", redirect: "error" })
      .catch(function () { throw new Failure(Date.now() > endsAt && endsAt ? "over" : "lost"); })
      .then(function (r) {
        if (r.status === 409) throw new Failure("other");
        if (r.status === 410) throw new Failure("gone");
        if (r.status === 204) return null;
        if (!r.ok) throw new Failure("lost");
        return r.arrayBuffer().then(function (b) { return new Uint8Array(b); });
      });
  }
  function explain(f) {
    if (f instanceof Failure && f.kind === "other") return say(W.otherPhone, false);
    if (f instanceof Failure && f.kind === "over") return say(W.timeOver, false);
    say(W.lost, true);
  }

  // A whole file, piece by piece. Each piece is tried three times, so a short Wi-Fi gap is not fatal.
  function whole(i, progress) {
    var parts = [], got = 0;
    function piece(p, tries) {
      return get("/f/" + i + "/" + p).then(function (body) {
        if (!body || body.length < 17) throw new Failure("lost");
        var last = body[0] === 1, plain;
        try { plain = unlock(FILE, i, p, last, body.subarray(1)); } catch (e) { throw new Failure("damaged"); }
        parts.push(plain);
        got += plain.length;
        if (progress) progress(Math.min(99, Math.floor(100 * got / Math.max(1, files[i].b))));
        return last ? new Blob(parts, { type: typeOf(files[i].n) }) : piece(p + 1, 0);
      }, function (f) {
        // After the screen was locked, Wi-Fi can take a while to come back: keep trying for
        // about a minute while the time lasts.
        if (f instanceof Failure && f.kind === "lost" && tries < 20 && Date.now() < endsAt) {
          return new Promise(function (ok) { setTimeout(ok, 3000); }).then(function () { return piece(p, tries + 1); });
        }
        throw f;
      });
    }
    return piece(0, 0);
  }

  function typeOf(name) {
    var e = (name.split(".").pop() || "").toLowerCase();
    return { jpg: "image/jpeg", jpeg: "image/jpeg", png: "image/png", webp: "image/webp", gif: "image/gif",
      heic: "image/heic", mp4: "video/mp4", mov: "video/quicktime", m4v: "video/mp4", pdf: "application/pdf",
      zip: "application/zip" }[e] || "application/octet-stream";
  }
  function saveBlob(blob, name) {
    var url = URL.createObjectURL(blob);
    var a = el("a");
    a.href = url; a.download = name; a.rel = "noopener";
    document.body.appendChild(a); a.click(); a.remove();
    setTimeout(function () { URL.revokeObjectURL(url); }, 60000);
  }

  // One file, large.
  function openFile(i) {
    var f = files[i];
    var sheet = el("div", "sheet");
    var bar = el("div", "bar");
    var status = el("p", "status", f.b > TOO_LARGE ? W.tooLarge : W.getting(0));
    bar.appendChild(button(W.close, function () { sheet.remove(); if (sheet.url) URL.revokeObjectURL(sheet.url); }));
    sheet.appendChild(bar);
    sheet.appendChild(el("p", "name", f.n));
    sheet.appendChild(status);
    document.body.appendChild(sheet);
    if (f.b > TOO_LARGE) return;
    whole(i, function (p) { status.textContent = W.getting(p); }).then(function (blob) {
      sheet.url = URL.createObjectURL(blob);
      var view = null;
      if (f.k === "p") { view = el("img", "large"); view.alt = ""; view.src = sheet.url; status.textContent = W.holdToSave; }
      else if (f.k === "v") { view = el("video", "large"); view.controls = true; view.playsInline = true; view.src = sheet.url; status.textContent = ""; }
      else status.textContent = "";
      if (view) sheet.insertBefore(view, status);
      bar.appendChild(button(W.save, function () { saveBlob(blob, f.n); status.textContent = W.saved; }));
    }, function (e) {
      status.textContent = e instanceof Failure && e.kind === "gone" ? W.gone : e instanceof Failure && e.kind === "damaged" ? W.damaged : e instanceof Failure && e.kind === "over" ? W.timeOver : W.lost;
    });
  }

  // CRC-32 and a ZIP without compression, for "Save all".
  var crcTable = (function () {
    var t = new Uint32Array(256);
    for (var n = 0; n < 256; n++) { var c = n; for (var k = 0; k < 8; k++) c = c & 1 ? 0xEDB88320 ^ (c >>> 1) : c >>> 1; t[n] = c >>> 0; }
    return t;
  })();
  function crc32(bytes, c) {
    c = c === undefined ? 0xFFFFFFFF : c;
    for (var i = 0; i < bytes.length; i++) c = crcTable[(c ^ bytes[i]) & 255] ^ (c >>> 8);
    return c;
  }
  function zip(entries) {
    var parts = [], central = [], offset = 0;
    function u16(v) { return [v & 255, (v >>> 8) & 255]; }
    function u32(v) { return [v & 255, (v >>> 8) & 255, (v >>> 16) & 255, (v >>> 24) & 255]; }
    entries.forEach(function (e) {
      var name = new TextEncoder().encode(e.name);
      var common = [].concat(u16(20), u16(0x0800), u16(0), u16(0), u16(0x21), u32(e.crc), u32(e.size), u32(e.size), u16(name.length), u16(0));
      var local = new Uint8Array([].concat(u32(0x04034b50), common));
      parts.push(local, name, e.blob);
      central.push(new Uint8Array([].concat(u32(0x02014b50), u16(20), common, u16(0), u16(0), u16(0), u32(0), u32(offset))), name);
      offset += local.length + name.length + e.size;
    });
    var size = central.reduce(function (s, c) { return s + c.length; }, 0);
    var end = new Uint8Array([].concat(u32(0x06054b50), u16(0), u16(0), u16(entries.length), u16(entries.length), u32(size), u32(offset), u16(0)));
    return new Blob(parts.concat(central, [end]), { type: "application/zip" });
  }
  // "Save all": one ZIP for each 400 MB, so a phone's memory is never overrun and no ZIP needs
  // more than 4 GB. Files already fetched are kept when the connection fails, and a second tap
  // goes on from there.
  var ZIP_BYTES = 400 * 1000 * 1000, saveAt = 0, failedAll = 0, zipNumber = 0;
  function saveAll(btn) {
    var wanted = files.map(function (f, i) { return i; }).filter(function (i) { return files[i].b <= TOO_LARGE; });
    var entries = [], used = {}, size = 0;
    btn.disabled = true;
    function flush() {
      if (!entries.length) return;
      zipNumber++;
      saveBlob(zip(entries), zipNumber === 1 && saveAt >= wanted.length && size === 0 ? "Basira.zip" : "Basira " + zipNumber + ".zip");
      entries = []; used = {}; size = 0;
    }
    function next() {
      if (saveAt >= wanted.length) {
        flush();
        btn.disabled = false;
        btn.textContent = failedAll ? W.notFetched(failedAll) : W.saveAll;
        return;
      }
      var i = wanted[saveAt];
      btn.textContent = W.saving(saveAt + 1, wanted.length);
      whole(i).then(function (blob) {
        return blob.arrayBuffer().then(function (b) {
          var bytes = new Uint8Array(b);
          var name = files[i].n, n = 2;
          while (used[name.toLowerCase()]) { var dot = files[i].n.lastIndexOf("."); name = dot > 0 ? files[i].n.slice(0, dot) + " (" + n + ")" + files[i].n.slice(dot) : files[i].n + " (" + n + ")"; n++; }
          used[name.toLowerCase()] = true;
          if (size + bytes.length > ZIP_BYTES) flush();
          entries.push({ name: name, blob: new Blob([bytes]), size: bytes.length, crc: (crc32(bytes) ^ 0xFFFFFFFF) >>> 0 });
          size += bytes.length;
        });
      }, function (e) { if (e instanceof Failure && (e.kind === "gone" || e.kind === "damaged")) { failedAll++; return; } throw e; })
        .then(function () { saveAt++; next(); }, function (e) {
          // What was fetched is saved; the next tap goes on from the file that failed.
          flush();
          btn.disabled = false;
          btn.textContent = W.saveRest;
          if (e instanceof Failure && (e.kind === "other" || e.kind === "over")) explain(e);
        });
    }
    if (saveAt >= wanted.length) { saveAt = 0; failedAll = 0; zipNumber = 0; }
    next();
  }

  // Previews come four at a time.
  var waiting = [], running = 0;
  function preview(i, img) {
    waiting.push([i, img]);
    pump();
  }
  function pump() {
    while (running < 4 && waiting.length && !stopped) {
      var job = waiting.shift();
      running++;
      (function (i, img) {
        get("/p/" + i).then(function (body) {
          if (!body) return;
          var plain = unlock(PREVIEW, i, 0, true, body);
          img.src = URL.createObjectURL(new Blob([plain], { type: "image/jpeg" }));
          img.className = "shown";
        }).catch(function () {}).then(function () { running--; pump(); });
      })(job[0], job[1]);
    }
  }

  function showMore() {
    var until = Math.min(files.length, shown + AT_ONCE);
    for (var i = shown; i < until; i++) {
      var tile = el("button", "tile");
      tile.setAttribute("aria-label", files[i].n);
      if (files[i].k === "p") {
        var img = el("img"); img.alt = "";
        tile.appendChild(img);
        preview(i, img);
      } else {
        tile.appendChild(el("span", "kind", (files[i].n.split(".").pop() || "").toUpperCase()));
        tile.appendChild(el("span", "small", files[i].n));
      }
      tile.addEventListener("click", openFile.bind(null, i));
      gridEl.appendChild(tile);
    }
    shown = until;
    moreEl.hidden = shown >= files.length;
  }

  function tick() {
    if (stopped) return;
    var left = Math.max(0, Math.ceil((endsAt - Date.now()) / 60000));
    timerEl.textContent = left > 0 ? W.left(left) : "";
    setTimeout(tick, 15000);
  }

  function show(list) {
    files = list.files;
    endsAt = Date.now() + list.left * 1000;
    main.textContent = "";
    var head = el("header");
    head.appendChild(el("h1", "", W.title));
    head.appendChild(el("p", "sub", W.files(files.length)));
    timerEl = el("p", "sub");
    head.appendChild(timerEl);
    var all = button(W.saveAll, function () { saveAll(all); });
    head.appendChild(all);
    head.appendChild(el("p", "note", W.unprotected));
    main.appendChild(head);
    gridEl = el("div", "grid");
    main.appendChild(gridEl);
    moreEl = button(W.more, showMore);
    moreEl.className = "btn more";
    main.appendChild(moreEl);
    showMore();
    tick();
  }

  // Nothing is asked until the user taps: a link preview or a camera's own browser that runs
  // the page by itself must not take the one-phone place.
  function begin() {
    main.textContent = W.opening;
    get("/hello")
      .then(function () { return get("/list"); })
      .then(function (body) {
        var text = new TextDecoder().decode(unlock(LIST, 0, 0, true, body));
        show(JSON.parse(text));
      })
      .catch(explain);
  }
  document.title = W.title;
  if (!key) return say(W.noKey, false);
  var welcome = el("div", "message");
  welcome.appendChild(el("h1", "", W.title));
  welcome.appendChild(button(W.showFiles, begin));
  main.appendChild(welcome);
})();
