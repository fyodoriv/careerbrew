//! A missing or failing speech engine names what to fix.
//! One test owns this process's `PATH`.

use careerbrew_voice::voice;
use std::os::unix::fs::PermissionsExt;

#[test]
fn a_broken_speech_engine_names_the_fix() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let audio = dir.join("answer.wav");
    std::fs::write(&audio, "synthetic").unwrap();
    let failed = voice::transcribe_with(&audio, "false {audio}").unwrap_err();
    assert!(failed.message.contains("speech-to-text failed (exit 1)"));
    assert!(voice::transcribe_with(&audio, "")
        .unwrap_err()
        .message
        .contains("stt_model"));

    let model = dir.join("missing.bin");
    let model = model.to_str().unwrap();
    std::env::set_var("PATH", dir);
    let no_cli = voice::whisper_command(model).unwrap_err();
    assert!(no_cli.message.contains("whisper-cli is not on PATH"));
    let cli = dir.join("whisper-cli");
    std::fs::write(&cli, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let no_model = voice::whisper_command(model).unwrap_err();
    assert!(no_model
        .message
        .contains("stt_model must point to an existing model file"));
}
