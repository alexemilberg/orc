/**
 * Which key sends a message: Enter (Shift+Enter starts a new line), or
 * Ctrl+Enter (Cmd+Enter on macOS), where Enter starts one. Set in Settings →
 * Chats and stored in localStorage, which every window shares.
 */
import { useSyncExternalStore } from "react";
import { isMac } from "./shortcuts";

export const SEND_KEY = "orc.send-key";

export type SendKey = "enter" | "mod-enter";

type KeyLike = Pick<KeyboardEvent, "key" | "shiftKey" | "ctrlKey" | "metaKey" | "altKey">;

/** Whether a key press in a message field sends it. `composing`: an input method is using the key. */
export function sends(e: KeyLike, composing: boolean, sendKey: SendKey, mac = isMac): boolean {
	if (e.key !== "Enter" || e.shiftKey || composing) return false;
	return sendKey === "enter" || (!e.altKey && (mac ? e.metaKey : e.ctrlKey));
}

export function sendKeyLabel(sendKey: SendKey, mac = isMac): string {
	return sendKey === "enter" ? "Enter" : mac ? "⌘Enter" : "Ctrl+Enter";
}

/** The key that starts a new line meanwhile. */
export function newLineLabel(sendKey: SendKey): string {
	return sendKey === "enter" ? "Shift+Enter" : "Enter";
}

const parse = (raw: string | null): SendKey => (raw === "mod-enter" ? raw : "enter");

function read(): SendKey {
	try {
		return parse(window.localStorage.getItem(SEND_KEY));
	} catch {
		return "enter";
	}
}

let current: SendKey | null = null;
const listeners = new Set<() => void>();

function set(next: SendKey): void {
	current = next;
	for (const listener of listeners) listener();
}

// A change made in another window; `key` is null when it cleared storage.
if (typeof window !== "undefined") {
	window.addEventListener("storage", (event) => {
		if (event.key === SEND_KEY || event.key === null) set(read());
	});
}

export function setSendKey(next: SendKey): void {
	try {
		window.localStorage.setItem(SEND_KEY, next);
	} catch {
		// Storage is full or unavailable; the choice then lasts until the page reloads.
	}
	set(next);
}

function subscribe(listener: () => void): () => void {
	listeners.add(listener);
	return () => listeners.delete(listener);
}

export function useSendKey(): SendKey {
	return useSyncExternalStore(subscribe, () => (current ??= read()));
}
