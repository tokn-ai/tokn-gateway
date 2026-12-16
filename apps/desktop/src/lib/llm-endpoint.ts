// Live supplies safe operation labels. Investigate also reads older usage
// records, which call the chat completions operation "chat".
const operations = new Set([
  "chat",
  "chat_completions",
  "messages",
  "responses",
  "responses_compact",
]);

export function isLlmEndpoint(value: string | null | undefined): boolean {
  return Boolean(value && operations.has(value.toLowerCase()));
}
