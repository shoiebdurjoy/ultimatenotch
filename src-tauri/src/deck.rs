//! The phone Deck: any phone (iPhone Safari, Android Chrome) becomes a
//! trackpad, a music remote and a volume knob for the PC. A page on the
//! local network, reached by a QR code: no app, no account. Off until the
//! user shows the code; the link works for a few hours, only with its
//! random token, and only on the same Wi-Fi.
//!
//! The page batches finger moves (about 30 a second) into small requests,
//! so the Wi-Fi is never flooded; each one becomes a single SendInput.

use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::share::{self, PhoneLink};

const LIFETIME: Duration = Duration::from_secs(8 * 60 * 60);
/// A single request never moves the pointer further than this.
const MAX_STEP: i32 = 400;

struct Link {
    token: String,
    until: Instant,
}

static LINK: LazyLock<Mutex<Option<Link>>> = LazyLock::new(Mutex::default);

fn link() -> std::sync::MutexGuard<'static, Option<Link>> {
    LINK.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the phone asks the PC to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeckInput {
    Move(i32, i32),
    Click { right: bool },
    Scroll(i32),
    PlayPause,
    Next,
    Previous,
    VolumeUp,
    VolumeDown,
    Mute,
    /// A named key or shortcut.
    Key(Key),
    Lock,
    ScreenOff,
}

/// Keys and shortcuts the phone can press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Enter,
    Backspace,
    Escape,
    Tab,
    Space,
    Up,
    Down,
    Left,
    Right,
    AltTab,
    ShowDesktop,
    Copy,
    Paste,
    Undo,
    SelectAll,
    CloseWindow,
    Fullscreen,
}

fn key_of(name: &str) -> Option<Key> {
    Some(match name {
        "enter" => Key::Enter,
        "backspace" => Key::Backspace,
        "esc" => Key::Escape,
        "tab" => Key::Tab,
        "space" => Key::Space,
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "alttab" => Key::AltTab,
        "desktop" => Key::ShowDesktop,
        "copy" => Key::Copy,
        "paste" => Key::Paste,
        "undo" => Key::Undo,
        "all" => Key::SelectAll,
        "close" => Key::CloseWindow,
        "full" => Key::Fullscreen,
        _ => return None,
    })
}

/// A query's text value, percent-decoded (`+` is a space).
fn query_text(query: &str, key: &str) -> Option<String> {
    let raw = query.split('&').filter_map(|kv| kv.split_once('=')).find(|(k, _)| *k == key)?.1;
    Some(crate::downloads::percent_decode(&raw.replace('+', " ")))
}

/// The Dock's apps, found among the Start menu's, for the phone's Apps panel.
fn deck_apps() -> Vec<crate::launcher::LaunchApp> {
    type Cached = Option<(Instant, Vec<crate::launcher::LaunchApp>)>;
    static CACHE: LazyLock<Mutex<Cached>> = LazyLock::new(Mutex::default);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, apps)) = cache.as_ref()
        && at.elapsed() < Duration::from_secs(600)
    {
        return apps.clone();
    }
    let all = crate::platform::list_apps();
    let names = crate::settings::get().widgets.dock_apps;
    let picked: Vec<_> = names
        .iter()
        .filter_map(|n| {
            let n = n.to_lowercase();
            all.iter().find(|a| a.name.to_lowercase() == n).or_else(|| all.iter().find(|a| a.name.to_lowercase().starts_with(&n))).cloned()
        })
        .take(12)
        .collect();
    *cache = Some((Instant::now(), picked.clone()));
    picked
}

#[tauri::command]
pub fn deck_start() -> Result<PhoneLink, String> {
    let (ip, port) = share::server_address()?;
    let token = share::new_token().map_err(|e| e.to_string())?;
    let url = format!("http://{ip}:{port}/d/{token}");
    let (qr_size, qr_path) = share::qr_code(&url)?;
    *link() = Some(Link {
        token: token.clone(),
        until: Instant::now() + LIFETIME,
    });
    log::info!("deck: a phone link was made");
    Ok(PhoneLink {
        token,
        url,
        qr_size,
        qr_path,
        expires_in_secs: LIFETIME.as_secs(),
    })
}

#[tauri::command]
pub fn deck_stop() {
    *link() = None;
}

/// A query's integer value: `x=12&y=-3`.
fn query_int(query: &str, key: &str) -> Option<i32> {
    query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == key)
        .and_then(|(_, v)| v.parse().ok())
}

/// The input a request asks for; None when it asks for nothing known.
pub fn input_of(action: &str, query: &str) -> Option<DeckInput> {
    let clamp = |v: i32| v.clamp(-MAX_STEP, MAX_STEP);
    Some(match action {
        "move" => DeckInput::Move(clamp(query_int(query, "x")?), clamp(query_int(query, "y")?)),
        "click" => DeckInput::Click { right: false },
        "right" => DeckInput::Click { right: true },
        "scroll" => DeckInput::Scroll(clamp(query_int(query, "y")?)),
        "play" => DeckInput::PlayPause,
        "next" => DeckInput::Next,
        "prev" => DeckInput::Previous,
        "volup" => DeckInput::VolumeUp,
        "voldown" => DeckInput::VolumeDown,
        "mute" => DeckInput::Mute,
        "key" => DeckInput::Key(key_of(&query_text(query, "k")?)?),
        "lock" => DeckInput::Lock,
        "screenoff" => DeckInput::ScreenOff,
        _ => return None,
    })
}

/// `/d/<token>` (the page) and `POST /d/<token>/<action>?…` (an input).
pub fn route(method: &str, target: &str, french: bool) -> Option<(&'static str, &'static str, String)> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut parts = path.trim_matches('/').split('/');
    if parts.next() != Some("d") {
        return None;
    }
    let token = parts.next()?;
    {
        let mut linked = link();
        match linked.as_ref() {
            Some(l) if l.until <= Instant::now() => {
                *linked = None;
                return None;
            }
            Some(l) if share::same_token(&l.token, token) => {}
            _ => return None,
        }
    }
    Some(match (method, parts.next(), parts.next()) {
        ("GET", None, _) => ("200 OK", "text/html; charset=utf-8", page(french)),
        ("GET", Some("apps"), None) => {
            let names: Vec<String> = deck_apps().into_iter().map(|a| a.name).collect();
            ("200 OK", "application/json; charset=utf-8", serde_json::to_string(&names).unwrap_or_default())
        }
        ("POST", Some("launch"), None) => {
            let app = query_int(query, "i").and_then(|i| deck_apps().into_iter().nth(i.max(0) as usize));
            match app.map(|a| crate::platform::launch_app(&a.id)) {
                Some(Ok(())) => ("204 No Content", "text/plain; charset=utf-8", String::new()),
                _ => ("400 Bad Request", "text/plain; charset=utf-8", String::new()),
            }
        }
        ("POST", Some("type"), None) => match query_text(query, "t") {
            Some(text) if !text.is_empty() && text.chars().count() <= 2000 => {
                crate::platform::deck_type(&text);
                ("204 No Content", "text/plain; charset=utf-8", String::new())
            }
            _ => ("400 Bad Request", "text/plain; charset=utf-8", String::new()),
        },
        ("POST", Some("download"), None) => match query_text(query, "u") {
            Some(link) if link.starts_with("http://") || link.starts_with("https://") => {
                tauri::async_runtime::spawn(crate::downloads::downloads_add(link, None, None));
                ("204 No Content", "text/plain; charset=utf-8", String::new())
            }
            _ => ("400 Bad Request", "text/plain; charset=utf-8", String::new()),
        },
        ("POST", Some(action), None) => match input_of(action, query) {
            Some(input) => {
                crate::platform::deck_input(input);
                ("204 No Content", "text/plain; charset=utf-8", String::new())
            }
            None => ("400 Bad Request", "text/plain; charset=utf-8", String::new()),
        },
        _ => ("404 Not Found", "text/plain; charset=utf-8", String::new()),
    })
}

fn page(french: bool) -> String {
    let (hint, foot) = if french {
        ("Glisse pour bouger · touche pour cliquer · deux doigts : défiler, ou clic droit", "Ultimate Notch · sur ton Wi-Fi seulement")
    } else {
        ("Slide to move · tap to click · two fingers: scroll, or tap for right-click", "Ultimate Notch · on your Wi-Fi only")
    };
    PAGE.replace("{lang}", if french { "fr" } else { "en" })
        .replace("{hint}", hint)
        .replace("{foot}", foot)
}

const PAGE: &str = r#"<!doctype html><html lang="{lang}"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1,maximum-scale=1,user-scalable=no,viewport-fit=cover">
<meta name="apple-mobile-web-app-capable" content="yes"><meta name="apple-mobile-web-app-status-bar-style" content="black-translucent">
<meta name="robots" content="noindex"><title>Deck</title><style>
*{box-sizing:border-box;-webkit-tap-highlight-color:transparent}
html,body{margin:0;height:100%;background:#000;color:#fff;font:15px -apple-system,system-ui,sans-serif;overscroll-behavior:none}
main{display:flex;flex-direction:column;gap:10px;height:100%;padding:max(12px,env(safe-area-inset-top)) 12px max(12px,env(safe-area-inset-bottom))}
nav{display:grid;grid-template-columns:repeat(3,1fr);gap:4px;padding:4px;border-radius:16px;background:#141416}
nav button{height:36px;font-size:14px;font-weight:600;background:none;color:#ffffff99}
nav button.on{background:#2a2a2e;color:#fff}
section{display:none;flex:1;flex-direction:column;gap:10px;min-height:0}
section.on{display:flex}
#pad{flex:1;border-radius:26px;background:radial-gradient(120% 90% at 50% 0%,#1d1d22,#0c0c0f);box-shadow:inset 0 0 0 1px #ffffff14;touch-action:none;display:grid;place-items:center;color:#ffffff50;font-size:13px;text-align:center;padding:24px;user-select:none;-webkit-user-select:none}
.row{display:grid;grid-template-columns:repeat(3,1fr);gap:8px}
.row4{grid-template-columns:repeat(4,1fr)}
button{height:54px;border:0;border-radius:16px;background:#1c1c1f;color:#fff;font:inherit;font-size:16px;touch-action:manipulation;transition:transform .12s,background .12s;user-select:none;-webkit-user-select:none}
button:active{transform:scale(.94);background:#2c2c30}
.small{font-size:13px;font-weight:600}
.wide{display:flex;gap:8px}
input{flex:1;min-width:0;height:50px;padding:0 14px;border:0;border-radius:16px;background:#1c1c1f;color:#fff;font:inherit;font-size:16px;outline:none}
.go{width:86px;background:#0a84ff;font-weight:700;font-size:14px}
.apps{display:grid;grid-template-columns:repeat(2,1fr);gap:8px;overflow:auto}
.apps button{font-size:14px;font-weight:600;text-align:left;padding:0 16px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
h3{margin:4px 2px 0;color:#ffffff60;font-size:12px;font-weight:700;letter-spacing:.5px;text-transform:uppercase}
.danger{background:#3a1416}
#toast{position:fixed;left:50%;bottom:calc(env(safe-area-inset-bottom) + 70px);transform:translateX(-50%);padding:10px 16px;border-radius:14px;background:#2c2c30;font-size:13px;opacity:0;transition:opacity .2s;pointer-events:none}
#toast.on{opacity:1}
footer{text-align:center;color:#ffffff38;font-size:11px}
</style></head><body><main>
<nav><button class="on" data-tab="pad">Pad</button><button data-tab="keys">Keys</button><button data-tab="more">Apps</button></nav>
<section id="s-pad" class="on">
<div id="pad">{hint}</div>
<div class="row"><button data-a="prev">⏮</button><button data-a="play">⏯</button><button data-a="next">⏭</button></div>
<div class="row"><button data-a="voldown">🔉</button><button data-a="mute">🔇</button><button data-a="volup">🔊</button></div>
</section>
<section id="s-keys">
<div class="wide"><input id="text" placeholder="Type, then Send" autocomplete="off" autocorrect="off"><button class="go" id="send">Send</button></div>
<div class="row row4"><button class="small" data-k="esc">Esc</button><button class="small" data-k="tab">Tab</button><button class="small" data-k="backspace">⌫</button><button class="small" data-k="enter">Enter</button></div>
<div class="row"><button class="small" data-k="space">Space</button><button data-k="up">↑</button><button class="small" data-k="full">F11</button></div>
<div class="row"><button data-k="left">←</button><button data-k="down">↓</button><button data-k="right">→</button></div>
<div class="row row4"><button class="small" data-k="copy">Copy</button><button class="small" data-k="paste">Paste</button><button class="small" data-k="undo">Undo</button><button class="small" data-k="all">All</button></div>
<div class="row"><button class="small" data-k="alttab">Alt+Tab</button><button class="small" data-k="desktop">Desktop</button><button class="small" data-k="close">Close</button></div>
</section>
<section id="s-more">
<h3>Download on the PC</h3>
<div class="wide"><input id="link" placeholder="Paste a link" autocomplete="off" inputmode="url"><button class="go" id="dl">Get</button></div>
<h3>Apps</h3>
<div class="apps" id="apps"></div>
<h3>Power</h3>
<div class="row"><button class="small" data-a="lock">🔒 Lock</button><button class="small" data-a="screenoff">🌙 Screen off</button><button class="small" data-k="desktop">🖥 Desktop</button></div>
</section>
<footer>{foot}</footer></main><div id="toast"></div><script>
const base=location.pathname.replace(/\/$/,"");
const send=(a,q="")=>fetch(base+"/"+a+(q?"?"+q:""),{method:"POST",keepalive:true}).then(r=>r.ok).catch(()=>false);
const toast=(t)=>{const e=document.getElementById("toast");e.textContent=t;e.classList.add("on");setTimeout(()=>e.classList.remove("on"),1400)};
const buzz=()=>navigator.vibrate&&navigator.vibrate(8);
document.querySelectorAll("nav button").forEach(b=>b.addEventListener("click",()=>{
 document.querySelectorAll("nav button").forEach(x=>x.classList.toggle("on",x===b));
 document.querySelectorAll("section").forEach(s=>s.classList.toggle("on",s.id==="s-"+b.dataset.tab));
 if(b.dataset.tab==="more")loadApps();}));
document.querySelectorAll("[data-a]").forEach(b=>b.addEventListener("click",()=>{buzz();send(b.dataset.a)}));
document.querySelectorAll("[data-k]").forEach(b=>b.addEventListener("click",()=>{buzz();send("key","k="+b.dataset.k)}));
const text=document.getElementById("text");
const sendText=()=>{if(!text.value)return;send("type","t="+encodeURIComponent(text.value)).then(ok=>toast(ok?"Sent":"Not sent"));text.value=""};
document.getElementById("send").addEventListener("click",sendText);
text.addEventListener("keydown",e=>{if(e.key==="Enter"){e.preventDefault();sendText()}});
const link=document.getElementById("link");
document.getElementById("dl").addEventListener("click",()=>{const u=link.value.trim();if(!u)return;
 send("download","u="+encodeURIComponent(u)).then(ok=>toast(ok?"Downloading on the PC":"Not a link"));link.value=""});
let loaded=false;
function loadApps(){if(loaded)return;loaded=true;fetch(base+"/apps").then(r=>r.json()).then(names=>{
 const box=document.getElementById("apps");box.innerHTML="";
 if(!names.length){box.textContent="Add apps to the Dock in the Hub";return}
 names.forEach((n,i)=>{const b=document.createElement("button");b.textContent=n;b.addEventListener("click",()=>{buzz();send("launch","i="+i).then(ok=>toast(ok?"Opening "+n:"Could not open"))});box.appendChild(b)})}).catch(()=>{loaded=false})}
const pad=document.getElementById("pad");
let dx=0,dy=0,sy=0,last=null,start=0,moved=0,fingers=0;
const SPEED=1.6;
setInterval(()=>{if(dx||dy){send("move","x="+Math.round(dx)+"&y="+Math.round(dy));dx=dy=0}
 if(sy){send("scroll","y="+Math.round(sy));sy=0}},33);
pad.addEventListener("touchstart",e=>{e.preventDefault();fingers=Math.max(fingers,e.touches.length);
 const t=e.touches[0];last={x:t.clientX,y:t.clientY};if(e.touches.length===1){start=Date.now();moved=0}},{passive:false});
pad.addEventListener("touchmove",e=>{e.preventDefault();const t=e.touches[0];if(!last)return;
 const mx=t.clientX-last.x,my=t.clientY-last.y;last={x:t.clientX,y:t.clientY};moved+=Math.abs(mx)+Math.abs(my);
 if(e.touches.length>=2){sy+=-my*2}else{const a=1+Math.min(Math.hypot(mx,my)/12,2);dx+=mx*SPEED*a;dy+=my*SPEED*a}},{passive:false});
pad.addEventListener("touchend",e=>{e.preventDefault();if(e.touches.length)return;
 if(Date.now()-start<220&&moved<10){buzz();send(fingers>=2?"right":"click")}last=null;fingers=0},{passive:false});
</script></body></html>"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_inputs_and_bounds_moves() {
        assert_eq!(input_of("move", "x=5&y=-3"), Some(DeckInput::Move(5, -3)));
        assert_eq!(input_of("move", "x=9999&y=0"), Some(DeckInput::Move(MAX_STEP, 0)));
        assert_eq!(input_of("move", "x=1"), None);
        assert_eq!(input_of("right", ""), Some(DeckInput::Click { right: true }));
        assert_eq!(input_of("scroll", "y=-40"), Some(DeckInput::Scroll(-40)));
        assert_eq!(input_of("format", ""), None);
        assert_eq!(input_of("key", "k=alttab"), Some(DeckInput::Key(Key::AltTab)));
        assert_eq!(input_of("key", "k=format"), None);
        assert_eq!(query_text("t=hello+w%C3%B6rld&x=1", "t").as_deref(), Some("hello wörld"));
    }

    #[test]
    fn an_unknown_token_gets_nothing() {
        assert!(route("GET", "/d/nope", false).is_none());
        assert!(route("GET", "/x/nope", false).is_none());
    }
}
