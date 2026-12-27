// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! How the phone's pages look: plain HTML of a few kilobytes, without a script. What a message
//! says is written here from the display blocks of `mailcraft-html`, never its own HTML.

use mailcraft_html::{Block, BlockKind, Marker, Span, is_safe_url};
use mailcraft_mime::Attachment;

use crate::pages::escape;

/// The furthest a table in a table is followed, and the most that is written of one message.
const DEEPEST: usize = 8;
const MOST_WRITTEN: usize = 2 << 20;

/// The look of the desktop app: its colours (`theme::Tokens`, light and dark), its ribbon, its list.
pub const STYLE: &str = "\
:root{color-scheme:light dark;--win:#f2f4f7;--panel:#f8f9fb;--bg:#fff;--ribbon:#fff;--line:#dde2ea;--strong:#b8c0cd;--text:#1d2330;--dim:#5a6273;--icon:#3a4252;--hover:#e8ecf2;--accent:#0f68f0;--link:#0634c4;--on:#fff;--soft:#e3edff;--field:#7f8a9e;--no:#8d1f1f;--nobg:#fbe4e4;--flag:#c4314b}\
@media(prefers-color-scheme:dark){:root{--win:#18181a;--panel:#1d1d1f;--bg:#222224;--ribbon:#2a2a2d;--line:#38383c;--strong:#55555b;--text:#eeeef0;--dim:#b6b6bc;--icon:#dedee2;--hover:#323236;--accent:#5aa2ff;--link:#8fbfff;--on:#08132b;--soft:#263451;--field:#84848b;--no:#ffd6d6;--nobg:#4a1f24;--flag:#f0677f}}\
*{box-sizing:border-box}\
[hidden]{display:none!important}\
body{margin:0;font:15px/1.45 Inter,\"Segoe UI\",system-ui,sans-serif;background:var(--win);color:var(--text);overflow-wrap:anywhere;padding-bottom:env(safe-area-inset-bottom)}\
a{color:var(--link)}\
svg.i{flex:none;width:20px;height:20px;fill:none;stroke:var(--icon);stroke-width:1.2;stroke-linecap:round;stroke-linejoin:round}\
svg.i .a{stroke:var(--accent)}\
svg.i .f{fill:var(--flag);stroke:none}\
svg.s{width:15px;height:15px}\
header{position:sticky;top:0;z-index:2;display:flex;align-items:center;gap:.25rem;height:calc(3rem + env(safe-area-inset-top));padding:env(safe-area-inset-top) .5rem 0;background:var(--win)}\
header h1{flex:1;min-width:0;margin:0 .25rem;font-size:1.05rem;font-weight:600;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}\
header a{display:flex;align-items:center;justify-content:center;min-width:44px;min-height:44px;border-radius:6px}\
header a:hover{background:var(--hover)}\
main{max-width:52rem;margin:0 auto;padding:0 .5rem .75rem}\
.sheet{background:var(--bg);border:1px solid var(--line);border-radius:8px;overflow:clip}\
.ribbon{display:flex;flex-wrap:wrap;align-items:center;gap:.15rem;margin:0 0 .5rem;padding:.3rem;background:var(--ribbon);border:1px solid var(--line);border-radius:8px}\
.ribbon form{display:contents}\
.ribbon hr{align-self:stretch;width:1px;margin:.2rem .3rem;border:0;background:var(--line)}\
.ribbon a,.ribbon button{display:flex;align-items:center;gap:.5rem;min-height:40px;padding:0 .65rem;border:0;border-radius:6px;background:none;color:var(--text);font:inherit;text-decoration:none;white-space:nowrap;cursor:pointer}\
.ribbon a:hover,.ribbon button:hover{background:var(--hover)}\
.ribbon .move{display:flex;gap:.25rem;align-items:center}\
.ribbon select{width:auto;max-width:13rem;min-height:36px;padding:.3rem .5rem}\
.fix{position:sticky;top:calc(3rem + env(safe-area-inset-top));z-index:1}\
.tabs{display:flex;align-items:center;gap:1.1rem;padding:.35rem 1rem 0;border-bottom:1px solid var(--line)}\
.tabs a{display:flex;align-items:center;min-height:42px;color:var(--text);text-decoration:none;border-bottom:2px solid transparent}\
.tabs a[aria-current]{color:var(--link);border-color:var(--accent)}\
.tabs .end{margin-left:auto;gap:.4rem;color:var(--dim);font-size:.9rem}\
ul{list-style:none;margin:0;padding:0}\
li>a,label.pick{position:relative;display:block;padding:.6rem 1rem .6rem 1.6rem;color:inherit;text-decoration:none;border-bottom:1px solid var(--line)}\
li:last-child>*{border-bottom:0}\
li>a:hover,label.pick:hover{background:var(--hover)}\
.top{display:flex;gap:.5rem;align-items:center}\
.top b,.top span{flex:1;min-width:0;font-size:1.05rem;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}\
.top span{font-weight:400}\
.top b{font-weight:600;color:var(--link)}\
.line{display:flex;gap:.5rem;align-items:baseline;font-size:.88rem}\
.line .s{flex:1;min-width:0}\
time,.n{flex:none;color:var(--dim)}\
.s,.p{white-space:nowrap;overflow:hidden;text-overflow:ellipsis}\
.p{color:var(--dim);font-size:.85rem}\
.new .line,.new time{font-weight:600;color:var(--text)}\
.new>*::before{content:\"\";position:absolute;left:.55rem;top:1.05rem;width:8px;height:8px;border-radius:50%;background:var(--accent)}\
label.pick{display:flex;gap:.8rem;align-items:center;margin:0;font-size:1rem;cursor:pointer}\
label.pick>div{flex:1;min-width:0}\
label.pick:has(:checked){background:var(--soft)}\
label.pick input{flex:none;width:1.2rem;height:1.2rem;margin:0;accent-color:var(--accent)}\
.pages{display:flex;justify-content:space-between;padding:.6rem .2rem}\
.pages a{display:flex;align-items:center;min-height:40px;padding:0 .7rem;border-radius:6px;text-decoration:none}\
.pages a:hover{background:var(--hover)}\
.none{padding:3rem 1rem;text-align:center;color:var(--dim)}\
.said{margin:0 0 .5rem;padding:.6rem .8rem;border:1px solid var(--line);border-radius:8px;background:var(--soft)}\
.no{background:var(--nobg);color:var(--no)}\
form{margin:0}\
input,textarea,select{width:100%;padding:.55rem .65rem;font:inherit;color:inherit;background:var(--bg);border:1px solid var(--field);border-radius:4px}\
input,textarea{font-size:16px}\
textarea{min-height:42vh;resize:vertical}\
textarea.short{min-height:9rem}\
label{display:block;margin:.6rem 0;color:var(--dim);font-size:.88rem}\
label input,label textarea{margin-top:.2rem;color:var(--text)}\
button{white-space:nowrap;min-height:40px;padding:.4rem .9rem;font:inherit;color:var(--text);background:var(--bg);border:1px solid var(--strong);border-radius:4px;cursor:pointer}\
button:hover{background:var(--hover)}\
.go,a.go{color:var(--on);background:var(--accent);border-color:var(--accent);font-weight:600}\
button.go:hover{background:var(--link);border-color:var(--link)}\
.pad{padding:.75rem 1rem;margin:0}\
.find{display:flex;gap:.5rem;margin:0 0 .5rem}\
.act{display:flex;flex-wrap:wrap;gap:.5rem;padding:.75rem 1rem}\
.act a{display:inline-flex;align-items:center;min-height:40px;padding:0 .9rem;border:1px solid var(--strong);border-radius:4px;color:var(--text);text-decoration:none}\
.who{padding:.9rem 1rem;border-bottom:1px solid var(--line)}\
.who h2{margin:0 0 .5rem;font-size:1.3rem;font-weight:600}\
.who div{color:var(--dim);font-size:.9rem}\
.files{display:flex;flex-wrap:wrap;gap:.5rem;padding:.6rem 1rem;border-bottom:1px solid var(--line)}\
.files a{display:flex;align-items:center;gap:.5rem;min-height:40px;padding:.3rem .7rem;border:1px solid var(--line);border-radius:4px;background:var(--panel);color:inherit;text-decoration:none}\
.text{padding:.5rem 1rem 1rem}\
.text p{margin:.55rem 0;white-space:pre-wrap}\
.text h3{margin:1rem 0 .3rem}\
.text pre{white-space:pre-wrap;font-size:.9rem}\
.text img{max-width:100%;height:auto}\
.text .q{margin-left:0;padding-left:.75rem;border-left:2px solid var(--strong);color:var(--dim)}\
.text table{border-collapse:collapse;max-width:100%}\
.text td,.text th{border:1px solid var(--line);padding:.3rem .5rem;vertical-align:top;text-align:left}\
.wide{overflow-x:auto}\
.tick{display:flex;align-items:center;gap:.6rem;min-height:40px}\
.tick input{width:1.2rem;height:1.2rem;margin:0;flex:none;accent-color:var(--accent)}\
.tick span{min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}\
iframe.sign{width:100%;height:12rem;border:1px solid var(--line);border-radius:4px;background:#fff}\
.askrow{display:flex;flex-wrap:wrap;gap:.5rem;margin-top:.6rem}\
.askrow button,.quick button{display:flex;align-items:center;gap:.5rem}\
.askrow .go svg.i{stroke:var(--on)}\
.talk{padding:.25rem 1rem}\
.talk>div{margin:.75rem 0;white-space:pre-wrap}\
.talk .you{margin-left:auto;width:fit-content;max-width:85%;padding:.5rem .75rem;border-radius:8px;background:var(--soft)}\
.talk .card{padding:.75rem;border:1px solid var(--strong);border-radius:8px;background:var(--panel);white-space:normal}\
.card p{white-space:pre-wrap;margin:.4rem 0}\
.card ul{margin:.4rem 0;color:var(--dim);font-size:.9rem}\
.card a.go{display:inline-flex;align-items:center;min-height:40px;margin-top:.4rem;padding:0 .9rem;border-radius:4px;text-decoration:none}\
.did{display:flex;align-items:center;gap:.4rem;margin:.6rem 0;color:var(--dim);font-size:.85rem}\
.did svg.i{width:15px;height:15px;stroke:var(--dim)}\
a.mark{display:inline-flex;vertical-align:-.3em;margin:0 .15em;padding:.1rem .3rem;border-radius:4px;background:var(--soft)}\
a.mark:hover{background:var(--hover)}\
a.mark svg.i{width:17px;height:17px}\
.refs{margin:0 0 .75rem;border:1px solid var(--line);border-radius:8px;overflow:clip}\
.refs li{border-bottom:1px solid var(--line)}\
.refs li:last-child{border-bottom:0}\
.refs li>a{display:grid;grid-template-columns:1fr auto;gap:0 .6rem;padding:.5rem .8rem .2rem;border:0}\
.refs li>a b{font-weight:600;color:var(--link)}\
.refs li>a time{font-size:.85rem}\
.refs li>a span{grid-column:1/-1;font-size:.9rem;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}\
.refs .ribbon{display:flex;flex-wrap:wrap;margin:0;padding:0 .3rem .3rem;border:0;background:none}\
.refs .ribbon button{flex-direction:row;gap:.35rem;min-height:36px;padding:0 .5rem;font-size:.85rem}\
.refs .ribbon svg.i{width:17px;height:17px}\
.refs .did{margin:0;padding:.2rem .8rem .5rem}\
.card b svg.i{vertical-align:-.3em;margin-right:.4rem}\
.card .act{padding:.6rem 0 0}\
.card .act a.go{margin:0;color:var(--on);border-color:var(--accent)}\
.hint{position:relative;margin:.75rem 1rem 0;padding:.5rem .8rem;border:1px solid var(--line);border-radius:8px;background:var(--panel)}\
.hint p{margin:.3rem 0}\
.hint form{display:inline}\
.hint ul{margin:.3rem 0;padding-left:1.1rem;list-style:disc}\
.hint .act{align-items:center;padding:.4rem 0}\
.hint .act a{gap:.4rem;background:var(--bg)}\
.hint .act span{display:inline-flex;align-items:center;gap:.4rem}\
.hint .did{vertical-align:middle}.hint .did+form{vertical-align:middle}\
.hint button{display:inline-flex;align-items:center;gap:.5rem}\
.hint .link{min-height:0;padding:0;border:0;background:none;color:var(--dim);font-size:.82rem;text-decoration:underline}\
.hint .did{display:inline-flex;margin-right:.6rem}\
.hint .did b{color:var(--text)}\
.answers{margin-bottom:1rem}\
.wait{height:11rem;padding:0;overflow:hidden}\
.wait.end{height:7.5rem;margin-bottom:1rem}\
.wait>.did{margin:.8rem}\
.wait iframe{position:absolute;inset:0;width:100%;height:100%;border:0}\
body:has(header:empty){background:var(--panel)}\
header:empty{display:none}\
header:empty+main{max-width:none;padding:0}\
header:empty+main .hint{margin:0;border:0;border-radius:0}\
.panel{display:none}\
.ribbon .large{display:none}\
.ribbon a[aria-current]{background:var(--soft);color:var(--link)}\
.ribbon .go{background:var(--accent);color:var(--on)}\
.ribbon .go svg.i{stroke:var(--on)}\
.askin{display:flex;gap:.5rem;align-items:center;margin:0 0 .5rem;padding:.35rem .35rem .35rem .8rem;border:1px solid var(--line);border-radius:8px;background:var(--bg)}\
.askin input{flex:1;min-width:0;border:0;background:none}\
.askin.more{overflow-x:auto;padding:0;border:0;background:none}\
.askin.more button{flex:none;min-height:34px;padding:.2rem .7rem;font-size:.85rem}\
.help{margin:.6rem 0;border:1px solid var(--line);border-radius:8px;background:var(--panel);padding:0 .8rem}\
.help summary{display:flex;align-items:center;gap:.5rem;min-height:42px;cursor:pointer}\
.help[open]{padding-bottom:.8rem}\
.help .wish{min-height:0}\
.quick{display:flex;flex-wrap:wrap;gap:.5rem;padding:.75rem 1rem}\
.quick button{white-space:normal;text-align:left}\
.askbar{padding:.75rem 1rem;border-top:1px solid var(--line);background:var(--panel)}\
.askbar textarea{min-height:4.5rem}\
#mic.on{color:#fff;background:#b3261e;border-color:#b3261e}\
#mic.on svg.i,#mic.on .a{stroke:#fff}\
#wait::after{content:\"\";display:inline-block;width:1em;height:1em;margin-left:.6em;vertical-align:-.15em;border:2px solid var(--dim);border-top-color:transparent;border-radius:50%;animation:r 1s linear infinite}\
@keyframes r{to{transform:rotate(1turn)}}\
@media(prefers-reduced-motion:reduce){#wait::after{animation:none}}\
.side{display:none}\
@media(max-width:40rem){.ribbon{display:grid;grid-template-columns:repeat(auto-fit,minmax(74px,1fr))}.ribbon hr{display:none}.ribbon a,.ribbon button{flex-direction:column;justify-content:center;gap:.15rem;min-height:52px;padding:.2rem;font-size:.78rem;overflow:hidden}.ribbon .move{grid-column:1/-1}.ribbon .move select{flex:1;max-width:none}.ribbon .move button{flex-direction:row;padding:0 .7rem;min-height:40px}}\
@media(min-width:60rem){\
main:has(.side){max-width:none;margin:0 .5rem 0 16.5rem;padding:0}\
body:has(.side) .menu{display:none}\
body:has(.side) header{padding-left:1rem}\
.side{display:block;position:fixed;left:.5rem;top:3rem;bottom:.5rem;width:15.5rem;padding:.5rem;overflow-y:auto;background:var(--panel);border:1px solid var(--line);border-radius:8px}\
.side a{position:relative;display:flex;gap:.5rem;align-items:center;min-height:30px;padding:0 .75rem;border-radius:4px;color:inherit;font-size:.92rem;text-decoration:none}\
.side a.under{padding-left:1.6rem}\
.side a:hover{background:var(--hover)}\
.side a[aria-current]{background:var(--soft);color:var(--link);font-weight:600}\
.side a[aria-current]::before{content:\"\";position:absolute;left:0;top:6px;bottom:6px;width:3px;border-radius:2px;background:var(--accent)}\
.side span{flex:1;min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}\
.side .n{color:var(--link);font-size:.85rem}\
.side hr{border:0;border-top:1px solid var(--line);margin:.5rem 0}\
}\
@media(min-width:75rem){\
.ribbon .small{display:none}\
.ribbon .large{display:flex}\
main:has(.panel){margin-right:26rem}\
.panel{display:block;position:fixed;right:.5rem;top:3rem;width:25rem;height:calc(100vh - 3.5rem);border:1px solid var(--line);border-radius:8px;background:var(--win)}\
}\
a:focus-visible,button:focus-visible,input:focus-visible,textarea:focus-visible,select:focus-visible{outline:2px solid var(--accent);outline-offset:1px}";

/// An icon of MailCraft's own set (`crates/ui-egui/src/icons.rs`), on the same 20-unit grid: ink,
/// and the accent on the part that is the action. An unknown name draws nothing.
pub fn icon(name: &str) -> String {
    let d = match name {
        "menu" => "<path d='M3 5.5h14M3 10h14M3 14.5h14'/>",
        "back" => "<path d='M16.5 10h-13M8 5.5 3.5 10 8 14.5'/>",
        "close" => "<path d='m5 5 10 10M15 5 5 15'/>",
        "search" => "<circle cx='8.5' cy='8.5' r='5.5'/><path d='m12.5 12.5 4.5 4.5'/>",
        "sync" => "<path d='M3.9 7.8A6.5 6.5 0 0 1 15.3 6.3M16.1 12.2A6.5 6.5 0 0 1 4.7 13.7M15.8 3v3.5h-3.5M4.2 17v-3.5h3.5'/>",
        "new" => {
            "<path d='M11 15.5H3.5a1 1 0 0 1-1-1v-9a1 1 0 0 1 1-1h13a1 1 0 0 1 1 1V11M2.5 5.5 10 11l7.5-5.5'/><path class='a' d='M16 13v5M13.5 15.5h5'/>"
        }
        "select" => "<rect x='3.5' y='3.5' width='13' height='13' rx='1'/><path class='a' d='m6.5 10 2.5 2.5L13.5 8'/>",
        "assistant" => "<path d='M8.5 3l1.7 5.8 5.8 1.7-5.8 1.7L8.5 18l-1.7-5.8L1 10.5l5.8-1.7z'/><path class='a' d='M16 2v5M13.5 4.5h5'/>",
        "reply" => "<path d='M3.5 8.5H10c3.5 0 6.5 2.5 6.5 7M7.5 4.5l-4 4 4 4'/>",
        "replyAll" => "<path d='M7 8.5h4.5c3 0 5.5 2.5 5.5 7M11 4.5l-4 4 4 4M6.5 4.5l-4 4 4 4'/>",
        "forward" => "<path d='M16.5 8.5H10c-3.5 0-6.5 2.5-6.5 7M12.5 4.5l4 4-4 4'/>",
        "edit" => "<path d='m3.5 16.5 1-4 9-9 3 3-9 9z'/><path class='a' d='m11.5 5.5 3 3'/>",
        "archive" => "<path d='M2.5 3.5h15v4h-15zM3.5 7.5v8a1 1 0 0 0 1 1h11a1 1 0 0 0 1-1v-8M8 10.5h4'/>",
        "trash" => "<path d='M3 5.5h14M8 5.5v-2h4v2M5 5.5v10a1 1 0 0 0 1 1h8a1 1 0 0 0 1-1v-10M8.5 8.5v5M11.5 8.5v5'/>",
        "flag" => "<path class='f' d='M4.5 3.5H16l-3.5 4 3.5 4H4.5z'/><path d='M4.5 2.5v15'/>",
        "unflag" => "<path d='M4.5 3.5H16l-3.5 4 3.5 4H4.5M4.5 2.5v15'/>",
        "read" => "<path d='M2.5 8.5 10 3.5l7.5 5v7a1 1 0 0 1-1 1h-13a1 1 0 0 1-1-1zM2.5 8.5 10 13l7.5-4.5'/>",
        "unread" => {
            "<path d='M11 15.5H3.5a1 1 0 0 1-1-1v-9a1 1 0 0 1 1-1h13a1 1 0 0 1 1 1V11M2.5 5.5 10 11l7.5-5.5'/><circle class='a' cx='15' cy='15' r='2'/>"
        }
        "move" => "<path d='M2.5 15.5v-11h5l2 2h8v9z'/><path class='a' d='M6 11h7.5M11 8.3l2.7 2.7-2.7 2.7'/>",
        "attach" => "<path d='m13 6-6 6a1.8 1.8 0 0 0 2.6 2.6l6.4-6.4a3.3 3.3 0 0 0-4.7-4.7L4.7 10a4.8 4.8 0 0 0 6.8 6.8L16 12.3'/>",
        "send" => "<path d='M2.5 3.5 17.5 10l-15 6.5 3-6.5zM5.5 10H11'/>",
        "mic" => "<rect x='7.5' y='2.5' width='5' height='9' rx='2.5'/><path d='M4.5 9.5a5.5 5.5 0 0 0 11 0M10 15v2.5M7.5 17.5h5'/>",
        "open" => {
            "<path d='M11 15.5H3.5a1 1 0 0 1-1-1v-9a1 1 0 0 1 1-1h13a1 1 0 0 1 1 1V9M2.5 5.5 10 11l7.5-5.5'/><path class='a' d='M12.5 13.5h5M15 11l2.5 2.5L15 16'/>"
        }
        "check" => "<path class='a' d='m4 10.5 4 4 8-9'/>",
        "calendar" => "<path d='M2.5 4.5h15v12h-15zM2.5 8h15M6.5 2.5v3M13.5 2.5v3'/><path class='a' d='M6 11h2M9 11h2M12 11h2M6 14h2M9 14h2'/>",
        "speaker" => "<path d='M3 7.5h3L10 4v12l-4-3.5H3z'/><path class='a' d='M12.5 7.5a4 4 0 0 1 0 5M14.5 5.5a7 7 0 0 1 0 9'/>",
        _ => "",
    };
    format!("<svg class=\"i\" viewBox=\"0 0 20 20\" aria-hidden=\"true\">{d}</svg>")
}

/// An icon with its words, as a command of the ribbon.
pub fn cmd(name: &str, words: &str) -> String {
    format!("{}<span>{words}</span>", icon(name))
}

/// A whole page: its bar (what it holds is HTML already) and what is under it.
pub fn page(french: bool, title: &str, bar: &str, main: &str) -> String {
    format!(
        "<!DOCTYPE html><html lang=\"{}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1, viewport-fit=cover\">\
         <title>{} · MailCraft</title><link rel=\"stylesheet\" href=\"/m/style.css\"><link rel=\"manifest\" href=\"/m/app.webmanifest\">\
         <link rel=\"icon\" href=\"/m/icon-128.png\"><link rel=\"apple-touch-icon\" href=\"/m/icon-256.png\">\
         <meta name=\"apple-mobile-web-app-title\" content=\"MailCraft\"><meta name=\"mobile-web-app-capable\" content=\"yes\">\
         <meta name=\"apple-mobile-web-app-capable\" content=\"yes\"></head><body><header>{bar}</header><main>{main}</main></body></html>",
        if french { "fr" } else { "en" },
        escape(title),
    )
}

fn span(out: &mut String, s: &Span) {
    let mut text = escape(&s.text);
    for (on, tag) in [(s.code, "code"), (s.strike, "s"), (s.italic, "i"), (s.bold, "b")] {
        if on {
            text = format!("<{tag}>{text}</{tag}>");
        }
    }
    match s.link.as_deref().filter(|l| is_safe_url(l) && !l.starts_with("cid:")) {
        Some(url) => {
            // (A mail address is written to here, not in another program.)
            let to = url.strip_prefix("mailto:").map(|a| format!("/m/new?to={}", encode(a.split('?').next().unwrap_or_default())));
            match to {
                Some(to) => out.push_str(&format!("<a href=\"{}\">{text}</a>", escape(&to))),
                None => out.push_str(&format!("<a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">{text}</a>", escape(url))),
            }
        }
        None => out.push_str(&text),
    }
}

/// `text` for a query of an address: what may stand for itself, and `%` for the rest.
pub fn encode(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

/// What the message `id` says, as HTML of ours.
pub fn body(id: &str, blocks: &[Block], files: &[Attachment]) -> String {
    let mut out = String::new();
    write(&mut out, id, blocks, files, 0);
    out
}

fn write(out: &mut String, id: &str, blocks: &[Block], files: &[Attachment], depth: usize) {
    for b in blocks {
        if out.len() > MOST_WRITTEN {
            return;
        }
        let spans = |out: &mut String| b.spans.iter().for_each(|s| span(out, s));
        let class = if b.quote > 0 { " class=\"q\"" } else { "" };
        let dir = if b.rtl { " dir=\"rtl\"" } else { "" };
        match &b.kind {
            BlockKind::Paragraph => {
                out.push_str(&format!("<p{class}{dir}>"));
                spans(out);
                out.push_str("</p>");
            }
            BlockKind::Heading(_) => {
                out.push_str(&format!("<h3{class}{dir}>"));
                spans(out);
                out.push_str("</h3>");
            }
            BlockKind::ListItem { marker, .. } => {
                let mark = match marker {
                    Marker::Bullet => "• ".to_string(),
                    Marker::Number(n) => format!("{n}. "),
                    Marker::Label(l) => format!("{} ", escape(l)),
                    Marker::None => String::new(),
                };
                out.push_str(&format!("<p{class}{dir}>{mark}"));
                spans(out);
                out.push_str("</p>");
            }
            BlockKind::Preformatted => {
                out.push_str(&format!("<pre{class}>"));
                spans(out);
                out.push_str("</pre>");
            }
            BlockKind::Rule => out.push_str("<hr>"),
            // Only a picture that came in the message: nothing is fetched from anywhere else.
            BlockKind::Image { src, .. } => {
                let cid = src.strip_prefix("cid:").map(|c| c.trim_matches(['<', '>']));
                let at = cid.and_then(|c| files.iter().position(|f| !f.content_id.is_empty() && f.content_id.trim_matches(['<', '>']) == c));
                if let Some(n) = at.filter(|n| files.get(*n).is_some_and(|f| picture(f).is_some())) {
                    out.push_str(&format!("<img alt=\"\" loading=\"lazy\" src=\"/m/e/{id}/file/{n}\">"));
                }
            }
            BlockKind::Table(t) if depth < DEEPEST => {
                // A table that lays a message out for a wide screen is read from the top down.
                if t.layout || t.columns < 2 {
                    t.rows.iter().flat_map(|r| &r.cells).for_each(|c| write(out, id, &c.blocks, files, depth + 1));
                    continue;
                }
                out.push_str("<div class=\"wide\"><table>");
                for row in &t.rows {
                    out.push_str("<tr>");
                    for c in &row.cells {
                        let tag = if c.header { "th" } else { "td" };
                        out.push_str(&format!("<{tag} colspan=\"{}\" rowspan=\"{}\">", c.colspan.clamp(1, 100), c.rowspan.clamp(1, 100)));
                        write(out, id, &c.blocks, files, depth + 1);
                        out.push_str(&format!("</{tag}>"));
                    }
                    out.push_str("</tr>");
                }
                out.push_str("</table></div>");
            }
            BlockKind::Table(_) => {}
        }
    }
}

/// The kind of a picture a browser may show, by its first bytes, whatever the message says of it.
pub fn picture(a: &Attachment) -> Option<&'static str> {
    let d = a.data.as_slice();
    if d.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if d.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if d.starts_with(b"GIF8") {
        Some("image/gif")
    } else if d.starts_with(b"RIFF") && d.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

/// Words a sender wrote as plain text: their lines, with the web addresses in them as links.
pub fn plain(text: &str) -> Vec<Block> {
    let line = |l: &str| {
        let quote = l.trim_start().starts_with('>');
        let mut spans = Vec::new();
        for (n, word) in l.split(' ').enumerate() {
            if n > 0 {
                spans.push(Span::plain(" "));
            }
            let bare = word.trim_start_matches(['<', '(']).trim_end_matches(['>', ')', '.', ',', ';', '!']);
            let web = (bare.starts_with("https://") || bare.starts_with("http://")) && is_safe_url(bare);
            match word.split_once(bare).filter(|_| web) {
                Some((before, after)) => spans.extend([Span::plain(before), Span::linked(bare, bare), Span::plain(after)]),
                None => spans.push(Span::plain(word)),
            }
        }
        let mut b = Block::new(BlockKind::Paragraph, spans);
        b.quote = u8::from(quote);
        b
    };
    // (Lines of one paragraph stay together: a block for each run of them.)
    let mut out: Vec<Block> = Vec::new();
    let mut fresh = true;
    for l in text.lines().take(20_000) {
        if l.trim().is_empty() {
            fresh = true;
            continue;
        }
        let b = line(l);
        match out.last_mut().filter(|last| !fresh && last.quote == b.quote) {
            Some(last) => {
                last.spans.push(Span::plain("\n"));
                last.spans.extend(b.spans);
            }
            None => out.push(b),
        }
        fresh = false;
    }
    out
}
