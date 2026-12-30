import { useEffect, useRef } from "react";
import type { SessionView } from "../../shared/bridge";
import { daemonOf } from "../../shared/daemon-ids";
import { api } from "./api";

/**
 * Keeps the sidebar's pull request icons current. The daemon asks a code host
 * only when a client wants it to, so while the sidebar shows, each of its
 * chats is asked about in turn: soon after its agent stops, and otherwise the
 * more often the likelier a change is. What changed arrives as a session event.
 */

/** After the agent stopped: it may just have opened or pushed to one. */
const STOPPED_GAP_MS = 15_000;
const WORKING_GAP_MS = 60_000;
/** One is open: its checks, review and merge happen elsewhere. */
const OPEN_GAP_MS = 2 * 60_000;
/** None yet, or all settled. */
const QUIET_GAP_MS = 10 * 60_000;
const TICK_MS = 15_000;

type Chat = Pick<SessionView, "id" | "status" | "prs">;

export interface Asked {
	at: number;
	/** The chat's status then or since, to tell when its agent stops. */
	status: string;
	/** The agent has stopped since. */
	stopped: boolean;
}

/** Notes which chats' agents stopped since they were last asked about. */
export function noteStopped(chats: Chat[], asked: Map<string, Asked>): void {
	for (const chat of chats) {
		const last = asked.get(chat.id);
		if (!last) continue;
		if (last.status === "working" && chat.status !== "working") last.stopped = true;
		last.status = chat.status;
	}
}

/** The chat to ask about now: one never asked about, else the one asked longest ago among those due. */
export function nextDue<C extends Chat>(chats: C[], asked: ReadonlyMap<string, Asked>, now: number): C | undefined {
	let next: C | undefined;
	let nextAt = Infinity;
	for (const chat of chats) {
		const last = asked.get(chat.id);
		if (!last) return chat;
		if (now - last.at >= gap(chat, last) && last.at < nextAt) {
			next = chat;
			nextAt = last.at;
		}
	}
	return next;
}

function gap(chat: Chat, last: Asked): number {
	if (last.stopped) return STOPPED_GAP_MS;
	if (chat.status === "working") return WORKING_GAP_MS;
	return chat.prs?.some((pr) => pr.state === "open" || pr.state === "draft") ? OPEN_GAP_MS : QUIET_GAP_MS;
}

/** Asks about `chats` while `enabled`: one at a time on each daemon, so a long list is no burst. */
export function usePullRefresh(chats: SessionView[], enabled: boolean): void {
	const current = useRef({ chats, enabled });
	current.current = { chats, enabled };
	const asked = useRef(new Map<string, Asked>());
	const running = useRef(new Set<string>());

	const run = useRef(async (daemonId: string) => {
		if (running.current.has(daemonId)) return;
		running.current.add(daemonId);
		try {
			while (current.current.enabled) {
				const mine = current.current.chats.filter((c) => daemonOf(c.id) === daemonId);
				const chat = nextDue(mine, asked.current, Date.now());
				if (!chat) return;
				// Noted first: one that fails waits its turn like the others.
				asked.current.set(chat.id, { at: Date.now(), status: chat.status, stopped: false });
				await api.getPullRequests(chat.id, true);
			}
		} finally {
			running.current.delete(daemonId);
		}
	});

	useEffect(() => {
		noteStopped(chats, asked.current);
		if (!enabled) return;
		const tick = () => {
			for (const id of new Set(current.current.chats.map((c) => daemonOf(c.id)))) void run.current(id);
		};
		tick();
		const timer = window.setInterval(tick, TICK_MS);
		return () => window.clearInterval(timer);
	}, [chats, enabled]);
}
