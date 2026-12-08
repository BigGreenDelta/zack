import { useCallback, useEffect, useRef, useState } from "react";
import { Button, Orb } from "../ui/Button";
import { cx } from "../ui/cx";
import { FieldMessage } from "../ui/Input";
import { IconMic } from "../ui/icons";
import { usePhone } from "../ui/media";
import { AudioPlayer } from "./VoiceMemo";

const maxDuration = 300_000;
const recordingTypes = [
  "audio/webm;codecs=opus",
  "audio/mp4;codecs=mp4a.40.2",
  "audio/mp4",
];

export function VoiceRecorder({
  file,
  onFile,
  busy,
  onActive,
}: {
  file: File | null;
  onFile: (file: File | null) => void;
  busy: boolean;
  onActive: (recording: boolean) => void;
}) {
  const phone = usePhone();
  const [stage, setStage] = useState<
    "idle" | "requesting" | "recording" | "stopping"
  >("idle");
  const [elapsed, setElapsed] = useState(0);
  const [level, setLevel] = useState(0);
  const [preview, setPreview] = useState("");
  const [error, setError] = useState("");
  const recorder = useRef<MediaRecorder | null>(null);
  const monitoring = useRef<{
    started: number;
    analyser?: AnalyserNode;
  } | null>(null);
  const dispose = useRef<(() => void) | null>(null);
  const mounted = useRef(false);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      dispose.current?.();
    };
  }, []);

  useEffect(() => {
    if (!file) return;
    const url = URL.createObjectURL(file);
    setPreview(url);
    return () => URL.revokeObjectURL(url);
  }, [file]);

  const stop = useCallback(() => {
    if (recorder.current?.state !== "recording") return;
    setStage("stopping");
    recorder.current.stop();
  }, []);

  useEffect(() => {
    const current = monitoring.current;
    if (stage !== "recording" || !current) return;
    const { started, analyser } = current;
    const samples = new Float32Array(analyser?.fftSize ?? 0);
    const tick = setInterval(() => {
      setElapsed(Math.min(maxDuration, performance.now() - started));
      if (analyser) {
        analyser.getFloatTimeDomainData(samples);
        const power = samples.reduce((sum, sample) => sum + sample * sample, 0);
        setLevel(Math.min(1, Math.sqrt(power / samples.length) * 4));
      }
    }, 100);
    const deadline = setTimeout(
      stop,
      Math.max(0, maxDuration - (performance.now() - started)),
    );
    return () => {
      clearInterval(tick);
      clearTimeout(deadline);
    };
  }, [stage, stop]);

  const start = async () => {
    setError("");
    if (
      !navigator.mediaDevices?.getUserMedia ||
      typeof MediaRecorder === "undefined"
    ) {
      setError("Audioaufnahme ist in diesem Browser nicht verfügbar.");
      return;
    }
    const mimeType = recordingTypes.find((type) =>
      MediaRecorder.isTypeSupported(type),
    );
    if (!mimeType) {
      setError("Dieser Browser unterstützt kein passendes Aufnahmeformat.");
      return;
    }

    setStage("requesting");
    onActive(true);
    let stream: MediaStream | undefined;
    try {
      stream = await navigator.mediaDevices.getUserMedia({
        audio: {
          channelCount: 1,
          echoCancellation: true,
          noiseSuppression: true,
        },
      });
      if (!mounted.current) {
        for (const track of stream.getTracks()) track.stop();
        return;
      }

      const capture = new MediaRecorder(stream, {
        mimeType,
        audioBitsPerSecond: 32_000,
      });
      const chunks: Blob[] = [];
      const started = performance.now();
      let audioContext: AudioContext | undefined;
      let analyser: AnalyserNode | undefined;
      try {
        audioContext = new AudioContext();
        void audioContext.resume().catch(() => undefined);
        analyser = audioContext.createAnalyser();
        audioContext.createMediaStreamSource(stream).connect(analyser);
      } catch {
        // The level meter is optional if Web Audio cannot initialize.
      }
      const clean = () => {
        monitoring.current = null;
        capture.onstop = null;
        capture.onerror = null;
        capture.ondataavailable = null;
        if (capture.state !== "inactive") capture.stop();
        for (const track of stream?.getTracks() ?? []) track.stop();
        void audioContext?.close().catch(() => undefined);
        dispose.current = null;
        recorder.current = null;
      };
      dispose.current = clean;
      recorder.current = capture;
      monitoring.current = { started, analyser };
      capture.ondataavailable = ({ data }) => {
        if (data.size) chunks.push(data);
        if (performance.now() - started >= maxDuration) stop();
      };
      capture.onstop = () => {
        const type = capture.mimeType || mimeType;
        const recorded = new File(
          chunks,
          type.startsWith("audio/mp4") ? "Sprachnotiz.mp4" : "Sprachnotiz.webm",
          { type },
        );
        clean();
        setStage("idle");
        onActive(false);
        if (recorded.size) onFile(recorded);
        else setError("Die Aufnahme ist leer.");
      };
      capture.onerror = () => {
        clean();
        setStage("idle");
        onActive(false);
        setError("Die Audioaufnahme ist fehlgeschlagen.");
      };
      capture.start(1_000);
      setElapsed(0);
      setLevel(0);
      setStage("recording");
    } catch (failure) {
      dispose.current?.();
      for (const track of stream?.getTracks() ?? []) track.stop();
      if (!mounted.current) return;
      setStage("idle");
      onActive(false);
      setError(
        failure instanceof DOMException && failure.name === "NotAllowedError"
          ? "Erlaube den Mikrofonzugriff, um aufzunehmen."
          : "Das Mikrofon konnte nicht geöffnet werden.",
      );
    }
  };

  // On a phone the preview takes a row of its own (the composer's footer
  // wraps); "Verwerfen" then shares the next one with the primary action.
  if (file)
    return (
      <div className="flex min-w-0 flex-1 items-center gap-2 max-sm:contents">
        {preview && (
          <AudioPlayer src={preview} label="Vorschau der Sprachnotiz" />
        )}
        <Button
          variant="ghost"
          size="sm"
          disabled={busy}
          onClick={() => onFile(null)}
        >
          Verwerfen
        </Button>
      </div>
    );

  const seconds = Math.floor(elapsed / 1_000);
  const live = stage === "recording" || stage === "stopping";
  return (
    <div className="flex min-w-0 flex-1 items-center gap-3">
      <span className="relative grid shrink-0 place-items-center max-sm:order-2">
        {/* The halo breathes with the microphone level; with reduced motion
            it holds still, and the timer shows that the recording runs. */}
        {live && (
          <span
            aria-hidden="true"
            className="pointer-events-none absolute inset-0 scale-(--halo) rounded-full bg-glut/35 transition-[scale] duration-100 ease-out motion-reduce:scale-[1.12] motion-reduce:transition-none"
            style={{ ["--halo" as string]: 1.12 + level * 0.5 }}
          />
        )}
        <Orb
          glass
          size={phone ? "lg" : "sm"}
          aria-label={live ? "Aufnahme stoppen" : "Sprachnotiz aufnehmen"}
          aria-pressed={live}
          disabled={busy || stage === "requesting" || stage === "stopping"}
          onClick={stage === "recording" ? stop : () => void start()}
          className={cx(
            live &&
              "bg-[rgb(60_24_22/0.7)] shadow-[inset_0_1px_0_rgb(255_255_255/0.2),0_0_0_2px_var(--color-glut),0_0_22px_rgb(255_111_74/0.6)]",
          )}
        >
          {live ? (
            <span className="size-[30%] rounded-[3px] bg-glut" />
          ) : (
            <IconMic size={phone ? 24 : 16} />
          )}
        </Orb>
      </span>
      <div className="min-w-0 text-meta leading-[18px] max-sm:flex-1">
        <p className="font-semibold text-text max-sm:text-[15px]">
          {live ? "Aufnahme läuft" : "Sprachnotiz"}
        </p>
        <p className="text-text-2">
          {stage === "requesting" ? (
            "Warte auf Mikrofon …"
          ) : live ? (
            <span className="tabular">
              {Math.floor(seconds / 60)}:{String(seconds % 60).padStart(2, "0")}{" "}
              / 5:00
            </span>
          ) : (
            <span className="sm:hidden">statt tippen</span>
          )}
        </p>
        {live && (
          <meter
            min={0}
            max={1}
            value={level}
            aria-label="Mikrofonpegel"
            className="sr-only"
          />
        )}
        <FieldMessage>{error}</FieldMessage>
      </div>
    </div>
  );
}
