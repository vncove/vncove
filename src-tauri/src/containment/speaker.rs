//! Reads a contained game's text aloud on Windows, for Ren'Py's self-voicing.
//!
//! Ren'Py speaks through a script of its own. Windows' script host wants to change the reader's
//! settings when it starts, so in a container it only shows an error. Ren'Py can start another
//! program instead, with the text as its argument, so it gets VNCove's own. That one runs like
//! anything else the game starts, inside the same container, where speech needs no permission.

use windows::core::{IUnknown, HSTRING};
use windows::Win32::Media::Speech::{ISpVoice, SpMMAudioOut, SpVoice, SPF_IS_NOT_XML};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_APARTMENTTHREADED};

/// Tells VNCove's program that it was started to speak.
const FLAG: &str = "VNCOVE_SPEAK";

/// What a game needs in its environment for this.
pub(super) fn env(program: &str) -> [(String, String); 2] {
    [("RENPY_TTS_COMMAND".into(), program.into()), (FLAG.into(), "1".into())]
}

/// Speak if this process was started for it. Returns the code to end with.
pub(super) fn run_if_requested() -> Option<i32> {
    std::env::var_os(FLAG)?;
    let text = std::env::args().nth(1).unwrap_or_default();
    Some(match speak(&text) {
        Ok(()) => 0,
        Err(why) => {
            eprintln!("{why}");
            1
        }
    })
}

/// Returns when it is said. Ren'Py ends this process if the reader goes on before that.
fn speak(text: &str) -> windows::core::Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let voice: ISpVoice = CoCreateInstance(&SpVoice, None, CLSCTX_ALL)?;
        // The usual sound output, by name: a container can't look up which one the reader chose for speech.
        let sound: IUnknown = CoCreateInstance(&SpMMAudioOut, None, CLSCTX_ALL)?;
        voice.SetOutput(&sound, true)?;
        voice.Speak(&HSTRING::from(text), SPF_IS_NOT_XML.0 as u32, None)
    }
}
