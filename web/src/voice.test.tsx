import { fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { VoicePractice } from "./voice";

afterEach(() => vi.unstubAllGlobals());

const VIEW = { item: { id: "beh-impact-1", topic: "behavioral", prompt: "Tell me about your proudest project.", mode: "learn" }, criteria: [{ id: "ownership", text: "Focused on own actions" }, { id: "result", text: "Gave a measurable result" }], stt: false };
const PROPOSAL = { transcript: "I decided", source: "typed", item: "beh-impact-1", met: ["ownership"], missed: ["result"], recorded: false, feedback: ["Practice: Gave a measurable result"] };
const RECORDED = { row: { met: ["result"], missed: ["ownership"], score: 0.5, rating: "hard" }, feedback: ["Score 50% -> hard; next review 2026-10-22.", "Practice: Focused on own actions"] };

function server() {
  return vi.fn((url: string, init?: RequestInit) => {
    const body = init?.body ? JSON.parse(String(init.body)) as Record<string, unknown> : {};
    const reply = !String(url).endsWith("/api/drill/voice") ? VIEW : body.confirm ? RECORDED : PROPOSAL;
    return Promise.resolve(new Response(JSON.stringify(reply)));
  });
}

function posts(fetchMock: ReturnType<typeof server>) {
  return fetchMock.mock.calls.filter(([url]) => String(url).endsWith("/api/drill/voice")).map(([, init]) => JSON.parse(String((init as RequestInit).body)) as Record<string, unknown>);
}

describe("VoicePractice", () => {
  it("without speech-to-text, names the local setup and proposes a grade for a typed answer", async () => {
    const fetchMock = server();
    vi.stubGlobal("fetch", fetchMock);
    render(<VoicePractice />);
    expect(await screen.findByText(/proudest project/)).toBeInTheDocument();
    expect(screen.getByText(/Speech-to-text is not set up/)).toBeInTheDocument();
    expect(screen.getByText("brew install ffmpeg")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Record answer" })).toBeNull();
    fireEvent.change(screen.getByLabelText("Typed answer"), { target: { value: "I decided" } });
    fireEvent.click(screen.getByRole("button", { name: "Grade typed answer" }));
    expect(await screen.findByText("Proposed: ownership")).toBeInTheDocument();
    expect(screen.getByRole("checkbox", { name: "Focused on own actions" })).toBeChecked();
    expect(screen.getByRole("checkbox", { name: "Gave a measurable result" })).not.toBeChecked();
    expect(screen.queryByText(/You said/)).toBeNull();
    expect(posts(fetchMock)).toEqual([{ item: "beh-impact-1", text: "I decided" }]);
  });

  it("records only the criteria the person ticked, and only after Record grade (#770)", async () => {
    const fetchMock = server();
    vi.stubGlobal("fetch", fetchMock);
    render(<VoicePractice />);
    fireEvent.change(await screen.findByLabelText("Typed answer"), { target: { value: "I decided" } });
    fireEvent.click(screen.getByRole("button", { name: "Grade typed answer" }));
    await screen.findByText("Proposed: ownership");
    expect(posts(fetchMock)).toHaveLength(1);  // the proposal records nothing
    fireEvent.click(screen.getByRole("checkbox", { name: "Focused on own actions" }));
    fireEvent.click(screen.getByRole("checkbox", { name: "Gave a measurable result" }));
    fireEvent.click(screen.getByRole("button", { name: "Record grade" }));
    expect(await screen.findByText("Met: result")).toBeInTheDocument();
    expect(screen.getByText("Practice: Focused on own actions")).toBeInTheDocument();
    expect(posts(fetchMock).at(-1)).toEqual({ item: "beh-impact-1", met: ["result"], source: "typed", confirm: true });
  });

  it("Next question drops a proposal without recording it", async () => {
    const fetchMock = server();
    vi.stubGlobal("fetch", fetchMock);
    render(<VoicePractice />);
    fireEvent.change(await screen.findByLabelText("Typed answer"), { target: { value: "I decided" } });
    fireEvent.click(screen.getByRole("button", { name: "Grade typed answer" }));
    await screen.findByText("Proposed: ownership");
    fireEvent.click(screen.getByRole("button", { name: "Next question" }));
    expect(screen.queryByLabelText("Voice result")).toBeNull();
    expect(posts(fetchMock).filter((b) => b.confirm)).toHaveLength(0);
  });

  it("starts one recording on two quick clicks, and leaving the page turns the microphone off (issue #3079)", async () => {
    const stopped = vi.fn();
    const stream = { getTracks: () => [{ stop: stopped }] };
    const getUserMedia = vi.fn(async () => stream);
    class Recorder {
      state = "inactive";
      stream = stream;
      onstop: (() => void) | null = null;
      start() { this.state = "recording"; }
      stop() { this.state = "inactive"; this.onstop?.(); }
    }
    vi.stubGlobal("MediaRecorder", Recorder);
    vi.stubGlobal("navigator", { mediaDevices: { getUserMedia } });
    const fetchMock = vi.fn<(url: string, init?: RequestInit) => Promise<Response>>(() => Promise.resolve(new Response(JSON.stringify({ ...VIEW, stt: true }))));
    vi.stubGlobal("fetch", fetchMock);
    const view = render(<VoicePractice />);
    const record = (await within(view.container).findByRole("button", { name: "Record answer" }));
    fireEvent.click(record);
    fireEvent.click(record);
    await within(view.container).findByRole("button", { name: "Stop and grade" });
    expect(getUserMedia).toHaveBeenCalledTimes(1);
    expect(stopped).not.toHaveBeenCalled();
    view.unmount();
    expect(stopped).toHaveBeenCalled();
    expect(fetchMock.mock.calls.filter(([, init]) => init?.method === "POST")).toEqual([]);
  });

  it("stops the microphone when the recorder cannot start (issue #3079)", async () => {
    const stopped = vi.fn();
    const stream = { getTracks: () => [{ stop: stopped }] };
    class Recorder {
      start() { throw new Error("synthetic recorder failure"); }
    }
    vi.stubGlobal("MediaRecorder", Recorder);
    vi.stubGlobal("navigator", { mediaDevices: { getUserMedia: vi.fn(async () => stream) } });
    vi.stubGlobal("fetch", vi.fn(() => Promise.resolve(new Response(JSON.stringify({ ...VIEW, stt: true })))));
    const view = render(<VoicePractice />);
    fireEvent.click(await within(view.container).findByRole("button", { name: "Record answer" }));
    const error = await within(view.container).findByRole("alert");
    expect(error).toHaveTextContent(/microphone.*type your answer/i);
    expect(error).toHaveTextContent("(synthetic recorder failure)");
    expect(stopped).toHaveBeenCalled();
    view.unmount();
  });
});

it.each(["conversion", "recorder", "upload"])("keeps audio for Retry after a %s failure (#3276)", async (failure) => {
  const stopped = vi.fn();
  const stream = { getTracks: () => [{ stop: stopped }] };
  class Recorder {
    stream = stream;
    ondataavailable?: (e: { data: Blob }) => void;
    onerror?: () => void;
    onstop?: () => void;
    start() {}
    stop() {
      if (failure === "recorder") this.onerror?.();
      this.ondataavailable?.({ data: new Blob(["abc"]) });
      this.onstop?.();
    }
  }
  vi.stubGlobal("MediaRecorder", Recorder);
  vi.stubGlobal("navigator", { mediaDevices: { getUserMedia: async () => stream } });
  const sent: string[] = [];
  vi.stubGlobal("fetch", vi.fn(async (_url: string, init?: RequestInit) => {
    if (!init?.body) return new Response(JSON.stringify({ ...VIEW, stt: true }));
    const body = JSON.parse(String(init.body));
    if (body.text) return new Response(JSON.stringify(PROPOSAL));
    if (body.confirm) return new Response(JSON.stringify({ error: "Question expired" }), { status: 400 });
    sent.push(body.audio);
    if (failure === "upload" && sent.length === 1) return new Response(JSON.stringify({ error: "Transcript empty. Speak closer." }), { status: 400 });
    return new Response(JSON.stringify({ ...PROPOSAL, source: "audio" }));
  }));
  const reader = vi.spyOn(FileReader.prototype, "readAsDataURL");
  if (failure === "conversion") reader.mockImplementationOnce(function (this: FileReader) {
    this.dispatchEvent(new ProgressEvent("error"));
  });
  render(<VoicePractice />);
  fireEvent.change(await screen.findByLabelText("Typed answer"), { target: { value: "I decided" } });
  fireEvent.click(screen.getByText("Grade typed answer"));
  fireEvent.click(await screen.findByRole("checkbox", { name: "Gave a measurable result" }));
  fireEvent.click(await screen.findByText("Record answer"));
  fireEvent.click(await screen.findByText("Stop and grade"));
  expect(await screen.findByRole("alert")).toHaveTextContent(/type your answer/i);
  reader.mockRestore();
  expect(stopped).toHaveBeenCalled();
  expect(screen.getByLabelText("Typed answer")).toBeEnabled();
  expect(sent).toHaveLength(failure === "upload" ? 1 : 0);
  if (failure === "upload") expect(screen.getByRole("alert")).toHaveTextContent(/Transcript empty. Speak closer.*Fix:/);
  expect(screen.getByRole("checkbox", { name: "Gave a measurable result" })).toBeChecked();
  expect(screen.getByText("Next question")).toBeEnabled();
  fireEvent.click(screen.getByText("Record grade"));
  expect(await screen.findByText(/Question expired/)).toHaveTextContent(/Could not save your grade.*Question expired.*Fix:/);
  fireEvent.click(screen.getByText("Retry"));
  expect(await screen.findByText(/You said:/)).toBeVisible();
  expect(screen.getByText("Proposed: ownership")).toBeVisible();
  expect(sent.at(-1)).toBe("YWJj");
});

it.each(["throw", "event"])("offers typing after a read-aloud %s failure (#3276)", async (mode) => {
  vi.stubGlobal("fetch", server());
  vi.stubGlobal("SpeechSynthesisUtterance", class {});
  vi.stubGlobal("speechSynthesis", { cancel() {}, speak(u: SpeechSynthesisUtterance) {
    if (mode === "throw") throw new Error("synthetic speech detail");
    u.onerror?.(new Event("error") as SpeechSynthesisErrorEvent);
  } });
  render(<VoicePractice />);
  fireEvent.click(await screen.findByText("Read question aloud"));
  expect(await screen.findByRole("alert")).toHaveTextContent(/read.*type your answer/i);
  expect(screen.getByRole("alert")).not.toHaveTextContent("synthetic speech detail");
  expect(screen.getByLabelText("Typed answer")).toBeEnabled();
});
