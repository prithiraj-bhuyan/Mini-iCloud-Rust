import { parse, stringify } from "lossless-json";
import type { ApiRequest } from "../types";

export class ApiError extends Error {
  constructor(
    message: string,
    public status = 0,
    public code = "",
  ) {
    super(message);
    this.name = "ApiError";
  }
}

export function decodeWire(text: string): unknown {
  return parse(text, undefined, {
    parseNumber: (raw) => {
      if (/^-?\d+$/.test(raw)) {
        const value = Number(raw);
        return Number.isSafeInteger(value) ? value : BigInt(raw);
      }
      return Number(raw);
    },
  });
}

export function encodeWire(value: unknown): string {
  const result = stringify(value);
  if (result === undefined) throw new Error("Cannot encode request");
  return result;
}

export async function api<T>(
  request: ApiRequest,
  expectedKind?: string,
  signal?: AbortSignal,
): Promise<T> {
  const controller = new AbortController();
  let timedOut = false;
  const timeout = window.setTimeout(() => {
    timedOut = true;
    controller.abort();
  }, 15000);
  const abort = () => controller.abort();
  signal?.addEventListener("abort", abort, { once: true });
  if (signal?.aborted) controller.abort();
  try {
    const response = await fetch("/api", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: encodeWire(request),
      signal: controller.signal,
    });
    const text = await response.text();
    let result: Record<string, unknown>;
    try {
      result = decodeWire(text) as Record<string, unknown>;
    } catch {
      throw new ApiError(
        "The device returned an unreadable response.",
        response.status,
      );
    }
    if (!result || typeof result !== "object")
      throw new ApiError(
        "Unexpected response from the device.",
        response.status,
      );
    if (!response.ok)
      throw new ApiError(
        String(result.message || "The request could not be completed."),
        response.status,
        String(result.code || ""),
      );
    if (expectedKind && result.kind !== expectedKind)
      throw new ApiError(
        "This device needs the latest backend. Restart it after building the project.",
      );
    return result as T;
  } catch (error) {
    if (error instanceof ApiError) throw error;
    if (timedOut)
      throw new ApiError(
        "The request timed out. Refresh before retrying a change; it may already have been saved.",
      );
    if (controller.signal.aborted) throw error;
    throw new ApiError(
      "Cannot reach this device. Check that its Rust node is running.",
    );
  } finally {
    clearTimeout(timeout);
    signal?.removeEventListener("abort", abort);
  }
}
