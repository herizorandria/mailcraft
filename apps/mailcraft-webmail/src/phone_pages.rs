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

pub const STYLE: &str = "\
:root{color-scheme:light dark;--bg:#fff;--soft:#f1f3f7;--line:#dfe3ea;--text:#1b2030;--dim:#5b6478;--accent:#1f5fc4;--on:#fff;--no:#8d1f1f;--nobg:#fbe4e4}\
@media(prefers-color-scheme:dark){:root{--bg:#12151c;--soft:#1c212c;--line:#2c3341;--text:#e8ebf2;--dim:#a0a9bc;--accent:#7aa9f5;--on:#0d1420;--no:#ffd6d6;--nobg:#4a1f24}}\
*{box-sizing:border-box}\
body{margin:0;font:16px/1.45 system-ui,sans-serif;background:var(--bg);color:var(--text);overflow-wrap:anywhere;padding-bottom:calc(5.5rem + env(safe-area-inset-bottom))}\
a{color:var(--accent)}\
header{position:sticky;top:0;z-index:1;display:flex;align-items:center;gap:.25rem;padding:calc(.35rem + env(safe-area-inset-top)) .5rem .35rem;background:var(--bg);border-bottom:1px solid var(--line)}\
header h1{flex:1;min-width:0;margin:0 .25rem;font-size:1.1rem;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}\
header a{display:flex;align-items:center;min-height:44px;padding:0 .65rem;text-decoration:none;font-weight:600}\
main{max-width:46rem;margin:0 auto}\
ul{list-style:none;margin:0;padding:0}\
li>a{display:block;padding:.7rem 1rem;color:inherit;text-decoration:none;border-bottom:1px solid var(--line)}\
li>a:active{background:var(--soft)}\
.top{display:flex;gap:.5rem;align-items:baseline}\
.top b,.top span{flex:1;min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}\
.top span{font-weight:400}\
time,.top .n,.n{flex:none;color:var(--dim);font-size:.85rem}\
.s,.p{white-space:nowrap;overflow:hidden;text-overflow:ellipsis}\
.p{color:var(--dim);font-size:.92rem}\
.new .s{font-weight:600}\
.new time{color:var(--accent);font-weight:700}\
.star{color:#c77700}\
.write{position:fixed;right:1rem;bottom:calc(1rem + env(safe-area-inset-bottom));padding:.9rem 1.3rem;border-radius:2rem;background:var(--accent);color:var(--on);font-weight:700;text-decoration:none;box-shadow:0 3px 12px #0004}\
.ai{right:auto;left:1rem;color:var(--accent);background:var(--bg);border:2px solid var(--accent)}\
.act a.soft{color:var(--accent);background:none;border:1px solid var(--accent)}\
.talk{padding:.5rem 1rem 0}\
.talk div{margin:.6rem 0;white-space:pre-wrap}\
.talk .you{margin-left:2.5rem;padding:.6rem .8rem;border-radius:.8rem;background:var(--soft)}\
.talk .card{padding:.8rem;border:1px solid var(--line);border-radius:.7rem}\
.card ul{margin:.4rem 0;color:var(--dim);font-size:.92rem}\
.card a.go{display:inline-flex;align-items:center;min-height:44px;margin-top:.5rem;padding:0 .95rem;border-radius:.5rem;background:var(--accent);color:var(--on);font-weight:600;text-decoration:none}\
.quick{display:flex;flex-wrap:wrap;gap:.5rem;padding:.5rem 1rem}\
.quick button{white-space:normal;text-align:left}\
.askbar{padding:.5rem 1rem 1rem}\
.askbar textarea{min-height:5rem}\
iframe.sign{width:100%;height:12rem;border:1px solid var(--line);border-radius:.5rem;background:#fff}\
textarea.short{min-height:9rem}\
.tick{display:flex;align-items:center;gap:.6rem;min-height:44px}\
.tick input{width:1.4rem;height:1.4rem;margin:0;flex:none}\
.tick span{min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}\
.askrow{display:flex;gap:.6rem;margin-top:.6rem}\
.askrow button{flex:1;min-height:56px;border-radius:2rem;font-size:1.05rem}\
#mic{border:2px solid var(--accent)}\
#mic.on{color:#fff;background:#b3261e;border-color:#b3261e}\
[hidden]{display:none!important}\
#wait::after{content:\"\";display:inline-block;width:1em;height:1em;margin-left:.6em;vertical-align:-.15em;border:2px solid var(--dim);border-top-color:transparent;border-radius:50%;animation:r 1s linear infinite}\
@keyframes r{to{transform:rotate(1turn)}}\
@media(prefers-reduced-motion:reduce){#wait::after{animation:none}}\
.pages{display:flex;justify-content:space-between;padding:1rem}\
.pages a{padding:.6rem 1rem;border:1px solid var(--line);border-radius:.5rem;text-decoration:none}\
.chips{display:flex;gap:.5rem;padding:.6rem 1rem;border-bottom:1px solid var(--line);overflow-x:auto}\
.chips a{flex:none;display:flex;align-items:center;min-height:44px;padding:0 .95rem;border:1px solid var(--line);border-radius:2rem;text-decoration:none;font-weight:600;font-size:.92rem}\
.chips a[aria-current]{background:var(--soft);border-color:var(--accent)}\
label.pick{display:flex;gap:.85rem;align-items:center;margin:0;padding:.7rem 1rem;color:inherit;font-size:1rem;border-bottom:1px solid var(--line)}\
label.pick>div{flex:1;min-width:0}\
label.pick:has(:checked){background:var(--soft)}\
label.pick input{flex:none;width:1.5rem;height:1.5rem;margin:0;accent-color:var(--accent)}\
.bulk{position:sticky;bottom:0;padding:.6rem 1rem calc(.6rem + env(safe-area-inset-bottom));background:var(--bg);border-top:1px solid var(--line)}\
.bulk div{display:flex;flex-wrap:wrap;gap:.5rem}\
.bulk div+div{margin-top:.5rem;flex-wrap:nowrap}\
.bulk button{flex:none;padding:.5rem .8rem}\
.bulk select{flex:1;min-width:0}\
.side{display:none}\
@media(min-width:60rem){\
.side{display:block;position:fixed;left:0;top:3.45rem;bottom:0;width:15rem;padding:.5rem;overflow-y:auto;border-right:1px solid var(--line)}\
.side a{display:flex;gap:.5rem;align-items:center;min-height:38px;padding:0 .75rem;border-radius:.5rem;color:inherit;text-decoration:none}\
.side a.under{padding-left:1.75rem}\
.side a:hover,li>a:hover,label.pick:hover{background:var(--soft)}\
.side a[aria-current]{background:var(--soft);color:var(--accent);font-weight:700}\
.side span{flex:1;min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}\
.side hr{border:0;border-top:1px solid var(--line);margin:.5rem 0}\
main:has(.side){max-width:64rem;margin:0 auto 0 15rem}\
.ai{left:17rem}}\
.none{padding:3rem 1rem;text-align:center;color:var(--dim)}\
.said{margin:.75rem 1rem;padding:.65rem .8rem;border-radius:.5rem;background:var(--soft)}\
.no{background:var(--nobg);color:var(--no)}\
form{margin:0}\
input,textarea,select{width:100%;padding:.7rem .75rem;font:inherit;color:inherit;background:var(--soft);border:1px solid var(--line);border-radius:.5rem}\
textarea{min-height:42vh;resize:vertical}\
label{display:block;margin:.7rem 0;color:var(--dim);font-size:.9rem}\
label input,label textarea{margin-top:.2rem;color:var(--text);font-size:1rem}\
button{white-space:nowrap;min-height:44px;padding:.5rem .95rem;font:inherit;font-weight:600;color:var(--accent);background:none;border:1px solid var(--line);border-radius:.5rem}\
button.go{color:var(--on);background:var(--accent);border-color:var(--accent)}\
.pad{padding:.75rem 1rem}\
.find{display:flex;gap:.5rem;padding:.75rem 1rem}\
.act{display:flex;flex-wrap:wrap;gap:.5rem;padding:.75rem 1rem;border-bottom:1px solid var(--line)}\
.act a{display:flex;align-items:center;min-height:44px;padding:0 .95rem;border-radius:.5rem;background:var(--accent);color:var(--on);font-weight:600;text-decoration:none}\
.act select{width:auto;max-width:12rem}\
.who{padding:.75rem 1rem;border-bottom:1px solid var(--line)}\
.who h2{margin:0 0 .4rem;font-size:1.25rem}\
.who div{color:var(--dim);font-size:.92rem}\
.files a{display:block;margin:.4rem 0;padding:.65rem .8rem;border:1px solid var(--line);border-radius:.5rem;text-decoration:none}\
.text{padding:.25rem 1rem 1rem}\
.text p{margin:.55rem 0;white-space:pre-wrap}\
.text h3{margin:1rem 0 .3rem}\
.text pre{white-space:pre-wrap;font-size:.9rem}\
.text img{max-width:100%;height:auto}\
.text .q{margin-left:0;padding-left:.75rem;border-left:3px solid var(--line);color:var(--dim)}\
.text table{border-collapse:collapse;max-width:100%}\
.text td,.text th{border:1px solid var(--line);padding:.3rem .5rem;vertical-align:top;text-align:left}\
.wide{overflow-x:auto}\
a:focus-visible,button:focus-visible,input:focus-visible,textarea:focus-visible,select:focus-visible{outline:3px solid var(--accent);outline-offset:2px}";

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
