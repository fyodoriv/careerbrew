import { useEffect, useRef, useState, type ReactNode } from "react";
import { explain } from "./act";
import { api } from "./api";
import type { DrillVoiceRecorded, DrillVoiceReply } from "./api";
import { keepDates, withCode } from "./text";
import { useData } from "./useData";
import { Section, State } from "./views";

// Voice practice (#56): the browser reads the question aloud (speechSynthesis, on this device),
// records the answer (MediaRecorder), and the careerbrew server transcribes it locally and grades it.
// The typed box is the fallback when there is no microphone or no speech-to-text engine.
// The keyword grade is only a proposal (#770): the person ticks what they really said, and
// only "Record grade" saves the attempt to the review schedule.

function toBase64(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => {
      const audio = String(r.result).split(",", 2)[1];
      if (audio) resolve(audio);
      else reject(new Error("Empty recording"));
    };
    r.onabort = () => reject(new Error("Recording read interrupted"));
    r.onerror = () => reject(r.error ?? new Error("could not read the recording"));
    r.readAsDataURL(blob);
  });
}

export function VoicePractice() {
  const q = useData(api.drill);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [recording, setRecording] = useState(false);
  const [error, setError] = useState<ReactNode>(null);
  // This mounted question owns the audio until grading succeeds or the person leaves.
  const [retry, setRetry] = useState<{ item: string; blob: Blob } | null>(null);
  const [reply, setReply] = useState<DrillVoiceReply | null>(null);
  const [chosen, setChosen] = useState<string[]>([]);
  const [recorded, setRecorded] = useState<DrillVoiceRecorded | null>(null);
  const [saving, setSaving] = useState(false);
  const rec = useRef<MediaRecorder | null>(null);
  const stopRecording = useRef<() => void>(() => {});
  const starting = useRef(false);
  const onPage = useRef(true);
  // Leaving the page turns the microphone off and grades nothing.
  useEffect(() => {
    onPage.current = true;
    return () => {
      onPage.current = false;
      const r = rec.current;
      if (!r) return;
      r.onstop = r.onerror = null;
      if (r.state !== "inactive") stopRecording.current();
      r.stream.getTracks().forEach((t) => t.stop());
    };
  }, []);
  const canSpeak = typeof window !== "undefined" && "speechSynthesis" in window;
  const canRecord = typeof navigator !== "undefined" && !!navigator.mediaDevices?.getUserMedia && typeof MediaRecorder !== "undefined";

  const readAloud = (prompt: string) => {
    const failed = () => setError("Could not read the question aloud. Try again or type your answer.");
    try {
      setError(null);
      window.speechSynthesis.cancel();
      const speech = new SpeechSynthesisUtterance(prompt);
      speech.onerror = (e) => { if (e.error !== "canceled" && e.error !== "interrupted") failed(); };
      window.speechSynthesis.speak(speech);
    } catch { failed(); }
  };

  const grade = async (item: string, answer: string | Blob) => {
    setBusy(true); setError(null);
    let converting = typeof answer !== "string";
    try {
      const body = typeof answer === "string" ? { text: answer } : { audio: await toBase64(answer), mime: answer.type };
      converting = false;
      if (!onPage.current) return;
      const r = await api.drillVoice({ item, ...body });
      setRetry(null); setReply(r); setChosen(r.met); setRecorded(null); setText("");
    } catch (e) {
      if (typeof answer === "string") setError(<>Could not grade your typed answer.<br />{withCode(explain(e))}</>);
      else {
        setRetry({ item, blob: answer });
        setError(converting ? "Could not convert the recording. Retry or type your answer."
          : <>Could not grade the recording. Retry or type your answer.<br />{withCode(explain(e))}</>);
      }
    } finally { setBusy(false); }
  };

  const confirm = async (r: DrillVoiceReply) => {
    setSaving(true); setError(null);
    try { setRecorded(await api.drillVoiceConfirm({ item: r.item, met: chosen, source: r.source })); }
    catch (e) { setError(<>Could not save your grade.<br />{withCode(explain(e))}</>); }
    finally { setSaving(false); }
  };

  const next = () => { setRetry(null); setError(null); setReply(null); setRecorded(null); setChosen([]); q.reload(); };
  const toggle = (id: string, on: boolean) => setChosen((c) => on ? [...c.filter((x) => x !== id), id] : c.filter((x) => x !== id));

  const toggleRecord = async (item: string) => {
    if (recording) { stopRecording.current(); return; }
    if (starting.current || rec.current) return; // one recording, even on a double click
    starting.current = true;
    setError(null);
    let stream: MediaStream | undefined;
    try {
      stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      if (!onPage.current) { stream.getTracks().forEach((t) => t.stop()); return; }
      const heard = stream;
      const r = new MediaRecorder(heard);
      const chunks: Blob[] = [];
      let failed = false;
      r.ondataavailable = (e) => chunks.push(e.data);
      // A recorder error precedes the final data and stop events. Never auto-grade partial audio.
      const onError = () => {
        failed = true;
        setRecording(false);
        setError("Recording stopped unexpectedly. Type your answer or try again.");
        heard.getTracks().forEach((t) => t.stop());
      };
      r.onerror = onError;
      stopRecording.current = () => {
        if (r.state === "inactive") return;
        try { r.stop(); } catch { onError(); }
      };
      r.onstop = () => {
        stopRecording.current = () => {};
        heard.getTracks().forEach((t) => t.stop());
        r.onstop = r.onerror = null;
        rec.current = null;
        setRecording(false);
        const blob = new Blob(chunks, { type: r.mimeType || "audio/webm" });
        if (!blob.size) setError("No sound was recorded. Record again or type your answer.");
        else if (failed) {
          setRetry({ item, blob });
          setError("Recording stopped early. Retry to send the captured part or type your answer.");
        } else void grade(item, blob);
      };
      rec.current = r; r.start(); setRecording(true);
    } catch (e) {
      stream?.getTracks().forEach((t) => t.stop()); // the recorder could not start
      rec.current = null;
      setError(`Could not start the microphone. Check microphone access or type your answer. (${e instanceof Error ? e.message : String(e)})`);
    }
    finally { starting.current = false; }
  };

  return (
    <Section title="Practice by voice" block="voice">
      <State q={q} label="a practice question">
        {(d) => !d.item ? <p className="empty">Nothing due. Come back when reviews are due.</p> : (
          <div className="stack">
            <p><span className="tag">{d.item.topic_label ?? d.item.topic}</span> {d.item.prompt}</p>
            <ul className="list small" aria-label="Rubric">{d.criteria.map((c) => <li key={c.id}>{c.text}</li>)}</ul>
            <p className="chips">
              {canSpeak && <button type="button" onClick={() => readAloud(d.item!.prompt)}>Read question aloud</button>}
              {d.stt && canRecord && <button type="button" disabled={busy || saving || !!retry} onClick={() => void toggleRecord(d.item!.id)}>{recording ? "Stop and grade" : "Record answer"}</button>}
            </p>
            {!d.stt && <p className="small muted">Speech-to-text is not set up. It runs only on this machine. Install whisper.cpp, then run <code>careerbrew config set stt_model &lt;model file&gt;</code>. Until then, type your answer.</p>}
            <p className="small muted">If your speech tool needs WAV, install ffmpeg to convert browser recordings. On macOS, run <code>brew install ffmpeg</code>.</p>
            <form onSubmit={(e) => { e.preventDefault(); if (text.trim() && !recording && !busy && !saving) void grade(d.item!.id, text); }}>
              <textarea aria-label="Typed answer" rows={4} value={text} onChange={(e) => setText(e.target.value)} placeholder="Or type your answer" />
              <button type="submit" disabled={busy || saving || recording || !text.trim()}>Grade typed answer</button>
              {busy && <span className="muted small working" aria-live="polite">Grading…</span>}
            </form>
            {error && <p className="callout callout-error" role="alert">{error}</p>}
            {retry && <div className="chips">
              <span>Retry sends the kept recording.{reply && !recorded && " Grading a new answer replaces the proposal. Next question discards the recording."}</span>
              <button type="button" disabled={busy || saving} onClick={() => void grade(retry.item, retry.blob)}>Retry</button>
            </div>}
            {reply && recorded && (
              <div aria-label="Voice result">
                {reply.source === "audio" && <p className="small"><em>You said:</em> {reply.transcript}</p>}
                <p>Met: {recorded.row.met.join(", ") || "none"}</p>
                <ul className="list small">{recorded.feedback.map((l) => <li key={l}>{keepDates(l)}</li>)}</ul>
                <button type="button" disabled={busy || recording} onClick={next}>Next question</button>
              </div>
            )}
            {reply && !recorded && (
              <div aria-label="Voice result">
                {reply.source === "audio" && <p className="small"><em>You said:</em> {reply.transcript}</p>}
                <p>Proposed: {reply.met.join(", ") || "none"}</p>
                <p className="small muted">A keyword match, not a judge: it can miss a paraphrase or count a word you negated. Tick only what you really said. Nothing is saved until you record it.</p>
                <ul className="checks" aria-label="Criteria met">
                  {d.criteria.map((c) => (
                    <li key={c.id}><label className="field"><input type="checkbox" checked={chosen.includes(c.id)} onChange={(e) => toggle(c.id, e.target.checked)} /> {c.text}</label></li>
                  ))}
                </ul>
                <p className="chips">
                  <button type="button" disabled={saving || busy || recording} onClick={() => void confirm(reply)}>Record grade</button>
                  <button type="button" disabled={saving || busy || recording} onClick={next}>Next question</button>
                  {saving && <span className="muted small working" aria-live="polite">Recording…</span>}
                </p>
              </div>
            )}
          </div>
        )}
      </State>
    </Section>
  );
}
