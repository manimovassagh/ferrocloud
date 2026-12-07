// Calls to the emulated services' own APIs, in their JSON protocol, so
// what the console does shows in the request log like any tool's.

/** A JSON reply; its fields differ per operation. */
export type Answer = Record<string, any>;

/** Calls `operation` of the service behind `target`; throws the error message it gives. */
export async function call(target: string, operation: string, input: object): Promise<Answer> {
  const response = await fetch("/", {
    method: "POST",
    headers: { "x-amz-target": `${target}.${operation}`, "content-type": "application/x-amz-json-1.0" },
    body: JSON.stringify(input),
  });
  const answer = (await response.json().catch(() => ({}))) as Answer;
  if (!response.ok) throw new Error(String(answer.message ?? answer.Message ?? `${operation}: ${response.status}`));
  return answer;
}

export const dynamodb = (operation: string, input: object): Promise<Answer> => call("DynamoDB_20120810", operation, input);

export const cloudwatch = (operation: string, input: object): Promise<Answer> => call("GraniteServiceVersion20100801", operation, input);
