// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The page's two buttons.

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    AudioBuffer, AudioContext, AudioContextOptions, Blob, BlobEvent, Document, Element, HtmlElement, MediaRecorder, MediaStream,
    MediaStreamConstraints, MediaStreamTrack, RecordingState, RequestInit, Response, SpeechSynthesisUtterance, Window,
};

fn page() -> Option<(Window, Document)> {
    let window = web_sys::window()?;
    let document = window.document()?;
    Some((window, document))
}

fn part(id: &str) -> Option<HtmlElement> {
    page()?.1.get_element_by_id(id)?.dyn_into().ok()
}

fn show(id: &str, on: bool) {
    if let Some(e) = part(id) {
        e.set_hidden(!on);
    }
}

/// Call `f` whenever `event` comes to `e`, for as long as the page lives.
fn on(e: &Element, event: &str, f: impl FnMut(web_sys::Event) + 'static) {
    let f = Closure::<dyn FnMut(web_sys::Event)>::new(f);
    let _ = e.add_event_listener_with_callback(event, f.as_ref().unchecked_ref());
    f.forget();
}

#[wasm_bindgen(start)]
pub fn start() {
    let Some((window, document)) = page() else { return };
    // While the assistant works the page says so. (Forms are sent by the browser as ever.)
    if let Some(body) = document.body() {
        on(&body, "submit", |_| working());
    }
    // (The page may come back out of the browser's memory, with "working" still on it.)
    let back = Closure::<dyn FnMut()>::new(|| show("wait", false));
    window.set_onpageshow(Some(back.as_ref().unchecked_ref()));
    back.forget();
    listen(&window);
    microphone(&window);
}

fn working() {
    show("trouble", false);
    show("wait", true);
    if let Some(wait) = part("wait") {
        wait.scroll_into_view();
    }
}

/// The button that reads the last answer aloud, and stops.
fn listen(window: &Window) {
    let (Some(button), Ok(voice)) = (part("listen"), window.speech_synthesis()) else { return };
    button.set_hidden(false);
    on(&button, "click", move |_| {
        if voice.speaking() {
            voice.cancel();
            return;
        }
        let words = part("last").and_then(|l| l.text_content()).unwrap_or_default();
        if let Ok(said) = SpeechSynthesisUtterance::new_with_text(&words) {
            if let Some(language) = page().and_then(|(_, d)| d.document_element()).and_then(|e| e.get_attribute("lang")) {
                said.set_lang(&language);
            }
            voice.speak(&said);
        }
    });
}

fn trouble(kind: &str) {
    show("wait", false);
    if let Some(e) = part("trouble") {
        e.set_text_content(e.get_attribute(&format!("data-{kind}")).as_deref());
        e.set_hidden(false);
    }
}

/// How the button looks and what it says: ready, or recording.
fn face(recording: bool) {
    let Some(mic) = part("mic") else { return };
    let _ = mic.class_list().toggle_with_force("on", recording);
    let _ = mic.set_attribute("aria-pressed", if recording { "true" } else { "false" });
    if let (Some(label), Some(text)) = (part("mic-label"), mic.get_attribute(if recording { "data-stop" } else { "data-speak" })) {
        label.set_text_content(Some(&text));
    }
}

type Going = Rc<RefCell<Option<MediaRecorder>>>;

fn microphone(window: &Window) {
    // (No such thing in an old browser, or where the page didn't come over HTTPS.)
    let has = |of: &JsValue, name: &str| js_sys::Reflect::get(of, &name.into()).is_ok_and(|v| !v.is_undefined());
    let Some(mic) = part("mic").filter(|_| has(window, "MediaRecorder") && has(&window.navigator(), "mediaDevices")) else { return };
    mic.set_hidden(false);
    let going: Going = Rc::default();
    on(&mic, "click", move |_| {
        let now = going.borrow().clone();
        match now {
            Some(recorder) => stop(&recorder),
            None => {
                let going = going.clone();
                spawn_local(async move {
                    if record(going.clone()).await.is_err() {
                        going.borrow_mut().take();
                        face(false);
                        trouble("denied");
                    }
                });
            }
        }
    });
}

fn stop(recorder: &MediaRecorder) {
    if recorder.state() != RecordingState::Inactive {
        let _ = recorder.stop();
    }
}

async fn record(going: Going) -> Result<(), JsValue> {
    let (window, _) = page().ok_or(JsValue::NULL)?;
    show("trouble", false);
    let ask = MediaStreamConstraints::new();
    ask.set_audio(&JsValue::TRUE);
    let stream: MediaStream = JsFuture::from(window.navigator().media_devices()?.get_user_media_with_constraints(&ask)?).await?.dyn_into()?;
    let recorder = MediaRecorder::new_with_media_stream(&stream)?;
    let pieces = js_sys::Array::new();
    let keep = pieces.clone();
    let taken = Closure::<dyn FnMut(BlobEvent)>::new(move |e: BlobEvent| {
        if let Some(piece) = e.data() {
            keep.push(&piece);
        }
    });
    recorder.set_ondataavailable(Some(taken.as_ref().unchecked_ref()));
    taken.forget();
    let theirs = going.clone();
    let over = Closure::<dyn FnMut()>::new(move || {
        theirs.borrow_mut().take();
        // The microphone is let go of, and the phone's mark for it goes out.
        for track in stream.get_tracks().iter() {
            if let Ok(track) = track.dyn_into::<MediaStreamTrack>() {
                track.stop();
            }
        }
        face(false);
        working();
        let pieces = pieces.clone();
        spawn_local(async move {
            if send(&pieces).await.is_err() {
                trouble("lost");
            }
        });
    });
    recorder.set_onstop(Some(over.as_ref().unchecked_ref()));
    over.forget();
    recorder.start()?;
    *going.borrow_mut() = Some(recorder.clone());
    face(true);
    let end = Closure::<dyn FnMut()>::new(move || stop(&recorder));
    window.set_timeout_with_callback_and_timeout_and_arguments_0(end.as_ref().unchecked_ref(), (super::LONGEST * 1000) as i32)?;
    end.forget();
    Ok(())
}

/// Send what was recorded, and show the page with the answer. The browser reads its own format
/// (WebM, MP4), so what leaves the phone is the same sound from all of them.
async fn send(pieces: &js_sys::Array) -> Result<(), JsValue> {
    let (window, _) = page().ok_or(JsValue::NULL)?;
    let whole = Blob::new_with_blob_sequence(pieces)?;
    let bytes: js_sys::ArrayBuffer = JsFuture::from(whole.array_buffer()).await?.dyn_into()?;
    let rate = AudioContextOptions::new();
    rate.set_sample_rate(super::RATE as f32);
    let context = AudioContext::new_with_context_options(&rate)?;
    let sound: AudioBuffer = JsFuture::from(context.decode_audio_data(&bytes)?).await?.dyn_into()?;
    let samples = sound.get_channel_data(0)?;
    let _ = context.close();
    let body = js_sys::Uint8Array::from(super::pcm(&samples).as_slice());
    let ask = RequestInit::new();
    ask.set_method("POST");
    ask.set_body(&body);
    let about = part("mic").and_then(|m| m.get_attribute("data-to")).ok_or(JsValue::NULL)?;
    let answer: Response = JsFuture::from(window.fetch_with_str_and_init(&about, &ask)).await?.dyn_into()?;
    if !answer.ok() {
        return Err(JsValue::NULL);
    }
    window.location().assign(&answer.url())
}
