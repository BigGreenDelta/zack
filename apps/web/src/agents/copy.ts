import { useEffect, useRef, useState } from "react";
import { copyTick, playSound } from "../settings/sound";
import { toast } from "../ui/Toast";

/** Copies text; `copied` is true for a moment afterwards. */
export function useCopy() {
  const [copied, setCopied] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const copy = async (text: string) => {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      playSound("error");
      toast.error("Kopieren nicht möglich. Bitte von Hand markieren.");
      return false;
    }
    copyTick();
    setCopied(true);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setCopied(false), 1600);
    return true;
  };
  return { copied, copy };
}
