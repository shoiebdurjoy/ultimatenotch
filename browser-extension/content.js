// The floating "Download" button, like IDM's: it appears when the page has
// played or loaded a video or audio, and lists what it found. In its own
// shadow root, so no page style can break it.

(() => {
  if (window.top !== window) return;
  let host = null;
  let shadow = null;
  let media = [];
  // The page plays a video or audio: offer the whole thing (any site).
  let playing = false;

  const size = (n) => (n > 1048576 ? `${(n / 1048576).toFixed(1)} MB` : n > 0 ? `${Math.round(n / 1024)} KB` : "");
  const nameOf = (url) => {
    try {
      return decodeURIComponent(new URL(url).pathname.split("/").filter(Boolean).pop() || "media");
    } catch {
      return "media";
    }
  };

  function render() {
    if (media.length === 0 && !playing) return;
    if (!host) {
      host = document.createElement("div");
      host.style.cssText = "position:fixed;right:18px;bottom:18px;z-index:2147483647";
      // Closed: the page cannot reach inside, nor click it from script.
      shadow = host.attachShadow({ mode: "closed" });
      document.documentElement.appendChild(host);
    }
    const root = shadow;
    root.innerHTML = `<style>
      *{box-sizing:border-box;font:13px -apple-system,Segoe UI,system-ui,sans-serif}
      .btn{display:flex;align-items:center;gap:8px;height:40px;padding:0 16px;border:0;border-radius:20px;cursor:pointer;color:#fff;
        background:rgba(20,20,26,.72);backdrop-filter:blur(18px) saturate(170%);box-shadow:inset 0 1px 0 rgba(255,255,255,.35),0 8px 24px rgba(0,0,0,.3);
        font-weight:600;transition:transform .15s}
      .btn:active{transform:scale(.95)}
      .menu{position:absolute;right:0;bottom:48px;width:320px;max-height:300px;overflow:auto;padding:6px;border-radius:16px;
        background:rgba(20,20,26,.82);backdrop-filter:blur(22px) saturate(170%);box-shadow:inset 0 1px 0 rgba(255,255,255,.3),0 12px 32px rgba(0,0,0,.35);display:none}
      .menu.on{display:block}
      .row{display:flex;align-items:center;gap:8px;width:100%;padding:8px 10px;border:0;border-radius:10px;background:none;color:#fff;cursor:pointer;text-align:left}
      .row:hover{background:rgba(255,255,255,.1)}
      .kind{flex:none;padding:2px 7px;border-radius:6px;font-size:10px;font-weight:700;text-transform:uppercase;background:rgba(10,132,255,.4)}
      .name{flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
      .size{flex:none;color:rgba(255,255,255,.55);font-size:11px}
    </style>
    <div class="menu"></div>
    <button class="btn">⬇ Download</button>`;
    const menu = root.querySelector(".menu");
    const best = document.createElement("button");
    best.className = "row";
    best.innerHTML = `<span class="kind">best</span><span class="name">This video, best quality with sound</span><span class="size"></span>`;
    best.addEventListener("click", (e) => {
      if (!e.isTrusted) return;
      best.querySelector(".size").textContent = "…";
      chrome.runtime.sendMessage({ page: location.href }, (r) => {
        best.querySelector(".size").textContent = r?.ok ? "✓ sent" : "app closed";
      });
    });
    menu.appendChild(best);
    for (const m of media) {
      const row = document.createElement("button");
      row.className = "row";
      row.innerHTML = `<span class="kind"></span><span class="name"></span><span class="size"></span>`;
      row.querySelector(".kind").textContent = m.type;
      row.querySelector(".name").textContent = nameOf(m.url);
      row.querySelector(".size").textContent = size(m.size);
      row.title = m.url;
      row.addEventListener("click", (e) => {
        if (!e.isTrusted) return;
        chrome.runtime.sendMessage({ download: m.url }, (r) => {
          row.querySelector(".size").textContent = r?.ok ? "✓ sent" : "app closed";
        });
      });
      menu.appendChild(row);
    }
    root.querySelector(".btn").addEventListener("click", (e) => {
      if (!e.isTrusted) return;
      menu.classList.toggle("on");
    });
  }

  // play does not bubble: caught on the way down, for every video and audio.
  const seen = (e) => {
    const el = e.target;
    if (!e.isTrusted || playing || !(el instanceof HTMLMediaElement)) return;
    // Not tiny previews or interface sounds: a real video, or audio longer than 20 s.
    if (el instanceof HTMLVideoElement ? el.clientWidth < 200 : !(el.duration > 20)) return;
    playing = true;
    render();
  };
  document.addEventListener("play", seen, true);
  document.addEventListener("loadedmetadata", seen, true);

  chrome.runtime.onMessage.addListener((msg) => {
    if (msg.media) {
      media = msg.media;
      render();
    }
  });
  chrome.runtime.sendMessage({ list: true }, (r) => {
    if (r?.media?.length) {
      media = r.media;
      render();
    }
  });
})();
