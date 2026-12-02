// Ultimate Notch Downloader: hands downloads and the media a page loads to
// Ultimate Notch, with the page's cookies and referrer, like IDM's extension.
// It talks only to the app on this PC (127.0.0.1); when the app is closed,
// the browser downloads as usual.

const APP = "http://127.0.0.1:47123";
const HEADERS = { "X-Ultimate-Notch": "1", "Content-Type": "application/json" };

// Media types and file endings worth offering.
const MEDIA_TYPE = /^(video\/|audio\/)|mpegurl|dash\+xml/i;
const MEDIA_EXT = /\.(mp4|webm|mkv|mov|m4v|mp3|m4a|aac|ogg|opus|wav|flac|m3u8|mpd)(\?|#|$)/i;
// Stream pieces are not what people want: the playlist is.
const SKIP = /\.(ts|m4s|key)(\?|#|$)|googlevideo\.com\/videoplayback.*[?&]range=/i;
const MIN_FILE = 200 * 1024;

let alive = { ok: false, at: 0 };
async function appAlive() {
  if (Date.now() - alive.at < 5000) return alive.ok;
  try {
    const r = await fetch(`${APP}/ping`, { headers: HEADERS, signal: AbortSignal.timeout(800) });
    alive = { ok: r.ok, at: Date.now() };
  } catch {
    alive = { ok: false, at: Date.now() };
  }
  return alive.ok;
}

async function cookiesFor(url) {
  try {
    const list = await chrome.cookies.getAll({ url });
    return list.map((c) => `${c.name}=${c.value}`).join("; ");
  } catch {
    return "";
  }
}

async function send(url, referrer, filename) {
  const body = {
    url,
    referrer: referrer || "",
    cookies: await cookiesFor(url),
    userAgent: navigator.userAgent,
    filename: filename || null,
  };
  const r = await fetch(`${APP}/add`, { method: "POST", headers: HEADERS, body: JSON.stringify(body) });
  return r.ok;
}

// The page itself: Ultimate Notch fetches its video or audio with yt-dlp,
// joined with its sound, from almost any site.
async function sendPage(url) {
  // An older Ultimate Notch would save the web page itself: it must say it can do this.
  const ping = await fetch(`${APP}/ping`, { headers: HEADERS, signal: AbortSignal.timeout(1500) }).then((p) => p.json()).catch(() => null);
  if (!ping?.page) return "update";
  const r = await fetch(`${APP}/add`, { method: "POST", headers: HEADERS, body: JSON.stringify({ url, page: true }) });
  return r.ok;
}

async function enabled() {
  const { takeOver = true } = await chrome.storage.local.get("takeOver");
  return takeOver;
}

// ---- Taking over the browser's downloads ----------------------------------
chrome.downloads.onCreated.addListener(async (item) => {
  const url = item.finalUrl || item.url;
  if (!/^https?:/i.test(url) || item.byExtensionId === chrome.runtime.id) return;
  if (item.fileSize > 0 && item.fileSize < MIN_FILE) return;
  if (!(await enabled()) || !(await appAlive())) return;
  try {
    await chrome.downloads.cancel(item.id);
    await chrome.downloads.erase({ id: item.id });
  } catch {
    return;
  }
  const name = (item.filename || "").split(/[\\/]/).pop();
  const ok = await send(url, item.referrer, name || null).catch(() => false);
  if (!ok) chrome.downloads.download({ url }); // the app refused it: the browser keeps it
});

// ---- Media the pages load --------------------------------------------------
const found = new Map(); // tabId -> Map(url -> {url, type, size})

function remember(tabId, entry) {
  if (tabId < 0) return;
  const list = found.get(tabId) ?? new Map();
  const key = entry.url.split("#")[0];
  if (list.has(key)) return;
  list.set(key, entry);
  found.set(tabId, list);
  chrome.action.setBadgeText({ tabId, text: String(list.size) }).catch(() => {});
  chrome.action.setBadgeBackgroundColor({ tabId, color: "#0a84ff" }).catch(() => {});
  chrome.tabs.sendMessage(tabId, { media: [...list.values()] }).catch(() => {});
}

chrome.webRequest.onResponseStarted.addListener(
  (d) => {
    if (d.statusCode >= 400 || SKIP.test(d.url)) return;
    const headers = d.responseHeaders ?? [];
    const type = headers.find((h) => h.name.toLowerCase() === "content-type")?.value ?? "";
    const size = Number(headers.find((h) => h.name.toLowerCase() === "content-length")?.value ?? 0);
    if (!(MEDIA_TYPE.test(type) || MEDIA_EXT.test(d.url))) return;
    const stream = /mpegurl|dash\+xml/i.test(type) || /\.(m3u8|mpd)(\?|#|$)/i.test(d.url);
    if (!stream && size > 0 && size < MIN_FILE) return;
    remember(d.tabId, { url: d.url, type: stream ? "stream" : type.startsWith("audio") ? "audio" : "video", size });
  },
  { urls: ["<all_urls>"], types: ["media", "xmlhttprequest", "other", "object"] },
  ["responseHeaders"],
);

chrome.tabs.onUpdated.addListener((tabId, info) => {
  if (info.status === "loading" && info.url) {
    found.delete(tabId);
    chrome.action.setBadgeText({ tabId, text: "" }).catch(() => {});
  }
});
chrome.tabs.onRemoved.addListener((tabId) => found.delete(tabId));

// The page's floating button asks for a download, or for what was found.
chrome.runtime.onMessage.addListener((msg, sender, reply) => {
  if (msg.page) {
    // The tab's own address, not what the page script claims.
    const url = sender.tab?.url ?? "";
    if (!/^https?:/i.test(url)) {
      reply({ ok: false });
      return false;
    }
    sendPage(url)
      .then((ok) => reply(ok === "update" ? { ok: false, update: true } : { ok }))
      .catch(() => reply({ ok: false }));
    return true;
  }
  if (msg.download) {
    send(msg.download, sender.tab?.url ?? "", msg.filename ?? null)
      .then((ok) => reply({ ok }))
      .catch(() => reply({ ok: false }));
    return true;
  }
  if (msg.list && sender.tab) {
    reply({ media: [...(found.get(sender.tab.id) ?? new Map()).values()] });
  }
  return false;
});

// The toolbar button turns the download takeover on and off.
chrome.action.onClicked.addListener(async () => {
  const takeOver = !(await enabled());
  await chrome.storage.local.set({ takeOver });
  chrome.action.setTitle({ title: takeOver ? "Ultimate Notch takes downloads: on" : "Ultimate Notch takes downloads: off" });
});
