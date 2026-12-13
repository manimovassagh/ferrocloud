// Calls to the emulated services' own APIs, in their JSON protocol or
// the query protocol (form fields in, XML out), so what the console does
// shows in the request log like any tool's.

import { state } from "./state";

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

/** A query-protocol call's parameters; empty and undefined ones aren't sent. */
export type Params = Record<string, string | number | boolean | undefined>;

/**
 * Calls `action` of `service` in the query protocol, signed with dummy
 * credentials for the service (in the console's region, or `inRegion`);
 * gives the reply's result element (EC2's replies have none: the whole
 * reply), or throws the error's message.
 */
export async function query(service: string, version: string, action: string, params: Params = {}, inRegion?: string): Promise<Element> {
  const form = new URLSearchParams({ Action: action, Version: version });
  for (const [key, value] of Object.entries(params)) if (value !== undefined && value !== "") form.set(key, String(value));
  const region = inRegion ?? state.health?.region ?? "us-east-1";
  const response = await fetch("/", {
    method: "POST",
    headers: {
      "content-type": "application/x-www-form-urlencoded; charset=utf-8",
      authorization: `AWS4-HMAC-SHA256 Credential=console/20200101/${region}/${service}/aws4_request, SignedHeaders=host, Signature=console`,
    },
    body: form,
  });
  const doc = new DOMParser().parseFromString(await response.text(), "application/xml");
  if (!response.ok) throw new Error(doc.getElementsByTagName("Message")[0]?.textContent ?? `${action}: ${response.status}`);
  return doc.getElementsByTagName(`${action}Result`)[0] ?? doc.documentElement;
}

/** An element's child by name. */
export function child(el: Element | undefined, name: string): Element | undefined {
  return el ? [...el.children].find((c) => c.localName === name) : undefined;
}

/** The text of an element's child, or "". */
export function field(el: Element | undefined, name: string): string {
  return child(el, name)?.textContent ?? "";
}

/** The children of `el`'s child `list`: the items of a list. */
export function items(el: Element | undefined, list: string): Element[] {
  return [...(child(el, list)?.children ?? [])];
}

export const rds = (action: string, params: Params = {}): Promise<Element> => query("rds", "2014-10-31", action, params);

export const cloudwatch = (operation: string, input: object): Promise<Answer> => call("GraniteServiceVersion20100801", operation, input);

/** EC2's API, in its own query protocol; `region` for a resource in another. */
export const ec2 = (action: string, params: Params = {}, region?: string): Promise<Element> => query("ec2", "2016-11-15", action, params, region);
