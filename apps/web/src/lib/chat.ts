import type { ChatMessage } from "./types";

/** A lost completion event can leave a saved answer looking like a failed request. */
export function hasSavedAnswer(
  messages: ChatMessage[],
  { text, messageCount }: { text: string; messageCount?: number },
) {
  // Older pending questions have no position. Keep them available to retry.
  return (
    messageCount !== undefined &&
    messages[messageCount]?.role === "user" &&
    messages[messageCount].content === text &&
    messages[messageCount + 1]?.role === "assistant"
  );
}
