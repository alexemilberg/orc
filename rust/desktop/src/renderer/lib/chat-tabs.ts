/**
 * The tabs of a chat's center column: the conversation, always first, then one
 * tab for file diffs, one for files, one for commits and one for sub-agents,
 * each showing what was last clicked.
 * Pure, so the rules are testable; `ChatPage` keeps one state per chat.
 */

export const CHAT_TAB = "chat";

export interface DiffTab {
	key: string;
	/** As the list had it (absolute from a turn, relative to the worktree from the rail); the daemon matches either. */
	path: string;
	/** Relative to the worktree where it is inside it. */
	display: string;
	/** Only this turn's edits; absent for every edit in the chat. */
	turnId?: string;
	/** 1-based, for the label. */
	turnNumber?: number;
	/** What git says is uncommitted, rather than the edits the agent made. */
	uncommitted?: boolean;
}

/** Everything one commit changed. */
export interface CommitTab {
	key: string;
	commit: { sha: string; subject: string };
}

/** A file as it is now, changed or not. */
export interface FileTab {
	key: string;
	/** A new object on every open, so opening the same line again goes back to it. */
	file: { path: string; display: string; line?: number };
}

/** One sub-agent's conversation. */
export interface AgentTab {
	key: string;
	/** `id` is the activity of the call that started it. */
	agent: { id: string; title: string };
}

export type ChatTab = DiffTab | CommitTab | FileTab | AgentTab;

export interface ChatTabs {
	tabs: ChatTab[];
	/** `CHAT_TAB` or another tab's key. */
	active: string;
}

export const NO_TABS: ChatTabs = { tabs: [], active: CHAT_TAB };

export function diffTabKey(display: string, turnId?: string, uncommitted = false): string {
	return `${uncommitted ? "git" : (turnId ?? "*")}\u0000${display}`;
}

function tabKind(tab: ChatTab): "agent" | "commit" | "file" | "diff" {
	return "agent" in tab ? "agent" : "commit" in tab ? "commit" : "file" in tab ? "file" : "diff";
}

/** Shows a tab in place of the open one of its kind (file diff, file, commit or sub-agent), or at the end. */
function showTab(state: ChatTabs, tab: ChatTab): ChatTabs {
	const at = state.tabs.findIndex((t) => tabKind(t) === tabKind(tab));
	return { tabs: at < 0 ? [...state.tabs, tab] : state.tabs.map((t, i) => (i === at ? tab : t)), active: tab.key };
}

/** Shows a file's diff in the one file diff tab, in place of the file it had. */
export function openDiff(state: ChatTabs, file: Omit<DiffTab, "key">): ChatTabs {
	return showTab(state, { ...file, key: diffTabKey(file.display, file.turnId, file.uncommitted) });
}

/** Shows a file in the one file tab, in place of the file it had. */
export function openFile(state: ChatTabs, file: FileTab["file"]): ChatTabs {
	return showTab(state, { key: `file\u0000${file.display}`, file: { ...file } });
}

/** Shows a commit's diff in the one commit tab, in place of the commit it had. */
export function openCommit(state: ChatTabs, { sha, subject }: CommitTab["commit"]): ChatTabs {
	return showTab(state, { key: `commit\u0000${sha}`, commit: { sha, subject } });
}

/** Shows a sub-agent in the one sub-agent tab, in place of the one it had. */
export function openAgent(state: ChatTabs, { id, title }: AgentTab["agent"]): ChatTabs {
	return showTab(state, { key: `agent\u0000${id}`, agent: { id, title } });
}

/** Closes a tab. Closing the selected one selects its left neighbour (the chat for the first). */
export function closeTab(state: ChatTabs, key: string): ChatTabs {
	const at = state.tabs.findIndex((t) => t.key === key);
	if (at < 0) return state;
	const tabs = state.tabs.filter((t) => t.key !== key);
	if (state.active !== key) return { ...state, tabs };
	return { tabs, active: at > 0 ? tabs[at - 1]!.key : CHAT_TAB };
}

export function selectTab(state: ChatTabs, key: string): ChatTabs {
	if (key !== CHAT_TAB && !state.tabs.some((t) => t.key === key)) return state;
	return state.active === key ? state : { ...state, active: key };
}

/** The file's name. */
export function fileName(path: string): string {
	return path.slice(path.lastIndexOf("/") + 1) || path;
}

/** What a diff tab says about its scope, e.g. "turn 3", "all turns" or "uncommitted". */
export function scopeLabel(tab: Pick<DiffTab, "turnId" | "turnNumber" | "uncommitted">): string {
	if (tab.uncommitted) return "uncommitted";
	if (!tab.turnId) return "all turns";
	return tab.turnNumber ? `turn ${tab.turnNumber}` : "one turn";
}
