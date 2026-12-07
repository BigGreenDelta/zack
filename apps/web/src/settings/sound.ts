import { getPrefs } from "./prefs";

/**
 * Two synthesized sounds, no audio files: the copy tick of the agents page
 * and the optional soft tick when a task is done. The audio context is
 * created on the first sound, which always follows a user gesture.
 */
let audio: AudioContext | null = null;

function context() {
  if (typeof window === "undefined" || !("AudioContext" in window)) return null;
  audio ??= new AudioContext();
  if (audio.state === "suspended") void audio.resume();
  return audio;
}

function ping(
  ctx: AudioContext,
  {
    at,
    from,
    to,
    gain,
    length,
    type,
  }: {
    at: number;
    from: number;
    to: number;
    gain: number;
    length: number;
    type: OscillatorType;
  },
) {
  const osc = ctx.createOscillator();
  const amp = ctx.createGain();
  osc.type = type;
  osc.frequency.setValueAtTime(from, at);
  osc.frequency.exponentialRampToValueAtTime(to, at + length);
  amp.gain.setValueAtTime(0.0001, at);
  amp.gain.exponentialRampToValueAtTime(gain, at + 0.003);
  amp.gain.exponentialRampToValueAtTime(0.0001, at + length);
  osc.connect(amp).connect(ctx.destination);
  osc.start(at);
  osc.stop(at + length + 0.02);
}

/** A short, bright tick: something was copied. */
export function copyTick() {
  if (getPrefs().muteCopyTick) return;
  const ctx = context();
  if (!ctx) return;
  const now = ctx.currentTime;
  ping(ctx, {
    at: now,
    from: 2600,
    to: 1900,
    gain: 0.09,
    length: 0.045,
    type: "sine",
  });
  ping(ctx, {
    at: now + 0.05,
    from: 3400,
    to: 2800,
    gain: 0.05,
    length: 0.06,
    type: "sine",
  });
}

/** A soft, low tick when a task is completed, if enabled in the settings. */
export function completeTick() {
  if (!getPrefs().completeSound) return;
  const ctx = context();
  if (!ctx) return;
  ping(ctx, {
    at: ctx.currentTime,
    from: 1180,
    to: 760,
    gain: 0.06,
    length: 0.11,
    type: "triangle",
  });
}
