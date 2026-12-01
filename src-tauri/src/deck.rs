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
        ("Glisse pour bouger, touche pour cliquer, deux doigts pour défiler ou clic droit.", "Ultimate Notch · sur ton Wi-Fi seulement")
    } else {
        ("Slide to move, tap to click, two fingers to scroll or right-click.", "Ultimate Notch · on your Wi-Fi only")
    };
    PAGE.replace("{lang}", if french { "fr" } else { "en" })
        .replace("{hint}", hint)
        .replace("{foot}", foot)
}

const PAGE: &str = r#"<!doctype html><html lang="{lang}"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1,maximum-scale=1,user-scalable=no,viewport-fit=cover">
<meta name="apple-mobile-web-app-capable" content="yes"><meta name="apple-mobile-web-app-status-bar-style" content="black-translucent">
<meta name="robots" content="noindex"><title>Deck</title><style>
*{box-sizing:border-box;-webkit-tap-highlight-color:transparent;user-select:none;-webkit-user-select:none}
html,body{margin:0;height:100%;background:#000;color:#fff;font:15px -apple-system,system-ui,sans-serif;overscroll-behavior:none}
main{display:flex;flex-direction:column;gap:12px;height:100%;padding:max(14px,env(safe-area-inset-top)) 14px max(14px,env(safe-area-inset-bottom))}
#pad{flex:1;border-radius:28px;background:radial-gradient(120% 90% at 50% 0%,#1d1d22,#0c0c0f);box-shadow:inset 0 0 0 1px #ffffff14;touch-action:none;display:grid;place-items:center;color:#ffffff55;font-size:13px;text-align:center;padding:24px;transition:box-shadow .2s}
#pad.on{box-shadow:inset 0 0 0 1px #ffffff30}
.row{display:grid;grid-template-columns:repeat(3,1fr);gap:10px}
button{height:58px;border:0;border-radius:18px;background:#1c1c1f;color:#fff;font:inherit;font-size:20px;touch-action:manipulation;transition:transform .12s,background .12s}
button:active{transform:scale(.94);background:#2c2c30}
footer{text-align:center;color:#ffffff40;font-size:11px}
</style></head><body><main>
<div id="pad">{hint}</div>
<div class="row"><button data-a="prev">⏮</button><button data-a="play">⏯</button><button data-a="next">⏭</button></div>
<div class="row"><button data-a="voldown">🔉</button><button data-a="mute">🔇</button><button data-a="volup">🔊</button></div>
<footer>{foot}</footer></main><script>
const base=location.pathname.replace(/\/$/,"");
const send=(a,q="")=>fetch(base+"/"+a+(q?"?"+q:""),{method:"POST",keepalive:true}).catch(()=>{});
document.querySelectorAll("[data-a]").forEach(b=>b.addEventListener("click",()=>send(b.dataset.a)));
const pad=document.getElementById("pad");
let dx=0,dy=0,sy=0,last=null,start=0,moved=0,fingers=0;
const SPEED=1.6;
setInterval(()=>{if(dx||dy){send("move","x="+Math.round(dx)+"&y="+Math.round(dy));dx=dy=0}
 if(sy){send("scroll","y="+Math.round(sy));sy=0}},33);
pad.addEventListener("touchstart",e=>{e.preventDefault();pad.classList.add("on");fingers=Math.max(fingers,e.touches.length);
 const t=e.touches[0];last={x:t.clientX,y:t.clientY};if(e.touches.length===1){start=Date.now();moved=0}},{passive:false});
pad.addEventListener("touchmove",e=>{e.preventDefault();const t=e.touches[0];if(!last)return;
 const mx=t.clientX-last.x,my=t.clientY-last.y;last={x:t.clientX,y:t.clientY};moved+=Math.abs(mx)+Math.abs(my);
 if(e.touches.length>=2){sy+=-my*2}else{const a=1+Math.min(Math.hypot(mx,my)/12,2);dx+=mx*SPEED*a;dy+=my*SPEED*a}},{passive:false});
pad.addEventListener("touchend",e=>{e.preventDefault();if(e.touches.length)return;pad.classList.remove("on");
 if(Date.now()-start<220&&moved<10){send(fingers>=2?"right":"click")}last=null;fingers=0},{passive:false});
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
    }

    #[test]
    fn an_unknown_token_gets_nothing() {
        assert!(route("GET", "/d/nope", false).is_none());
        assert!(route("GET", "/x/nope", false).is_none());
    }
}
