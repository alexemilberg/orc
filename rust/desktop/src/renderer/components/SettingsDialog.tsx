import { useEffect, useSyncExternalStore } from "react";
import { Bell, Folder, Keyboard, MessageSquare, Palette, Server, SlidersHorizontal, SquareArrowOutUpRight, XIcon, type LucideIcon } from "lucide-react";
import { Dialog as DialogPrimitive } from "radix-ui";
import { DialogOverlay, DialogPortal } from "@/components/ui/dialog";
import { cn } from "@/lib/utils";
import { useUpdateState } from "../hooks";
import { isSettingsShortcut } from "../lib/shortcuts";
import { AppearanceSection } from "./AppearanceSettings";
import { ChatsSection } from "./ChatSettings";
import { GeneralSection } from "./GeneralSettings";
import { NotificationsSection } from "./NotificationSettings";
import { OpenInSection } from "./OpenInSettings";
import { ProjectsSection } from "./ProjectSettings";
import { ServerSection } from "./ServerSettings";
import { ShortcutsSection } from "./ShortcutSettings";

type SectionId = "general" | "appearance" | "notifications" | "shortcuts" | "chats" | "projects" | "open-in" | "server";

/** The app itself first, then the work done in it. */
const SECTIONS: { id: SectionId; label: string; Icon: LucideIcon }[][] = [
	[
		{ id: "general", label: "General", Icon: SlidersHorizontal },
		{ id: "appearance", label: "Appearance", Icon: Palette },
		{ id: "notifications", label: "Notifications", Icon: Bell },
		{ id: "shortcuts", label: "Shortcuts", Icon: Keyboard },
	],
	[
		{ id: "chats", label: "Chats", Icon: MessageSquare },
		{ id: "projects", label: "Projects", Icon: Folder },
		{ id: "open-in", label: "Open in", Icon: SquareArrowOutUpRight },
		{ id: "server", label: "Servers", Icon: Server },
	],
];

interface SettingsView {
	open: boolean;
	section: SectionId;
	/** The project shown under Projects; null for the first. */
	projectId: string | null;
}

let view: SettingsView = { open: false, section: "general", projectId: null };
const openListeners = new Set<() => void>();
function setView(change: Partial<SettingsView>) {
	view = { ...view, ...change };
	openListeners.forEach((l) => l());
}

/** Opens Settings where it was last. */
export function openSettings(): void {
	setView({ open: true });
}

export function openProjectSettings(projectId: string): void {
	setView({ open: true, section: "projects", projectId });
}

/** Mount once per window: the dialog and its shortcut. */
export function SettingsHost() {
	const shown = useSyncExternalStore(
		(listener) => {
			openListeners.add(listener);
			return () => openListeners.delete(listener);
		},
		() => view,
	);
	useEffect(() => {
		const onKey = (e: KeyboardEvent) => {
			if (!isSettingsShortcut(e)) return;
			e.preventDefault();
			openSettings();
		};
		window.addEventListener("keydown", onKey);
		return () => window.removeEventListener("keydown", onKey);
	}, []);
	return <SettingsDialog view={shown} />;
}

/**
 * App settings: one modal, a quiet navigation rail on the left and the
 * section's grouped rows on the right (DESIGN.md, Modal composition). Every
 * choice saves as it is made, so there is no Save button; the ✕ closes it.
 */
function SettingsDialog({ view: { open, section, projectId } }: { view: SettingsView }) {
	const current = SECTIONS.flat().find((s) => s.id === section)!;
	const version = useUpdateState().current;
	return (
		<DialogPrimitive.Root open={open} onOpenChange={(next) => setView({ open: next })}>
			<DialogPortal>
				<DialogOverlay />
				<DialogPrimitive.Content
					className={cn(
						// The same size for every section, as wide as its rows read well; a small window it nearly fills.
						"@container/settings fixed inset-0 z-overlay m-auto flex h-[min(46rem,100dvh-2rem)] w-[min(60rem,100vw-2rem)] flex-col overflow-hidden",
						// The page's own surface, so the groups stand one step off it as cards.
						"rounded-lg border border-border bg-background text-settings-label shadow-(--shadow-popover)",
						"data-[state=open]:animate-modal-in data-[state=closed]:animate-modal-out motion-reduce:animate-none",
					)}
					onOpenAutoFocus={(event) => {
						// Land on the current section, not the close button.
						const target = (event.currentTarget as HTMLElement | null)?.querySelector<HTMLElement>('nav button[aria-current="page"]');
						if (!target) return;
						event.preventDefault();
						target.focus({ preventScroll: true });
					}}
				>
					{/*
					  From 36rem: the rail down the left, the section's title over its rows.
					  Narrower: "Settings" on top, the sections in a row under it, then the rows
					  at full width.
					*/}
					<div
						className={cn(
							"grid min-h-0 flex-1 grid-cols-1 grid-rows-[auto_auto_minmax(0,1fr)] [grid-template-areas:'head'_'nav'_'body']",
							"@xl/settings:grid-cols-[12.5rem_minmax(0,1fr)] @xl/settings:grid-rows-[auto_minmax(0,1fr)] @xl/settings:[grid-template-areas:'nav_head'_'nav_body']",
						)}
					>
						<header className="flex items-center justify-between gap-2 py-3 pr-3 pl-7 [grid-area:head] @xl/settings:pt-5 @xl/settings:pb-4 @xl/settings:pr-5 @xl/settings:pl-12">
							<DialogPrimitive.Title className="min-w-0 truncate text-heading-sm font-semibold text-foreground">
								<span className="@xl/settings:hidden">Settings</span>
								<span className="hidden @xl/settings:inline">{current.label}</span>
							</DialogPrimitive.Title>
							<DialogPrimitive.Description className="sr-only">orc's settings for this computer</DialogPrimitive.Description>
							<DialogPrimitive.Close
								aria-label="Close settings"
								className="flex size-7 shrink-0 items-center justify-center rounded-(--radius-control) text-muted-foreground outline-none hover:bg-interactive-hover hover:text-foreground focus-visible:bg-interactive-hover"
							>
								<XIcon aria-hidden className="size-4" />
							</DialogPrimitive.Close>
						</header>
						<aside className="flex min-w-0 flex-col border-b border-(--color-border-settings-dialog-header) [grid-area:nav] @xl/settings:border-b-0 @xl/settings:bg-card">
							<p className="hidden px-5 pt-6 pb-3 text-sm font-semibold text-foreground @xl/settings:block">Settings</p>
							<nav
								aria-label="Settings sections"
								className="flex gap-1 overflow-x-auto px-4.5 pb-2 [scrollbar-width:none] @xl/settings:min-h-0 @xl/settings:flex-1 @xl/settings:flex-col @xl/settings:gap-5 @xl/settings:overflow-x-visible @xl/settings:overflow-y-auto @xl/settings:px-2.5 @xl/settings:pb-3"
							>
								{SECTIONS.map((group) => (
									<div key={group[0]!.id} className="flex shrink-0 gap-1 @xl/settings:flex-col @xl/settings:gap-0.5">
										{group.map(({ id, label, Icon }) => (
											<button
												key={id}
												type="button"
												// In a small window the sections are a strip that scrolls.
												ref={id === section ? showInStrip : undefined}
												aria-current={id === section ? "page" : undefined}
												onClick={() => setView({ section: id })}
												className={cn(
													"flex h-8 shrink-0 items-center gap-2.5 rounded-(--radius-control) px-2.5 text-left text-sm whitespace-nowrap text-muted-foreground outline-none hover:bg-interactive-hover hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset @xl/settings:w-full",
													id === section && "bg-interactive-active text-foreground hover:bg-interactive-active",
												)}
											>
												<Icon aria-hidden className="size-4 shrink-0" />
												<span className="min-w-0 truncate">{label}</span>
											</button>
										))}
									</div>
								))}
							</nav>
							<p className="hidden px-5 pb-4 text-control text-passive tabular-nums @xl/settings:block">orc {version}</p>
						</aside>
						<div key={section} className="settings-dialog-body @container/pane flex min-h-0 flex-col gap-7 overflow-y-auto [scrollbar-gutter:stable] px-3 pt-3 pb-4 [grid-area:body] @xl/settings:px-8 @xl/settings:pt-1 @xl/settings:pb-8">
							<SectionBody id={section} projectId={projectId} />
						</div>
					</div>
				</DialogPrimitive.Content>
			</DialogPortal>
		</DialogPrimitive.Root>
	);
}

function showInStrip(button: HTMLButtonElement | null) {
	button?.scrollIntoView({ block: "nearest", inline: "nearest" });
}

function SectionBody({ id, projectId }: { id: SectionId; projectId: string | null }) {
	switch (id) {
		case "general":
			return <GeneralSection />;
		case "appearance":
			return <AppearanceSection />;
		case "notifications":
			return <NotificationsSection />;
		case "shortcuts":
			return <ShortcutsSection />;
		case "chats":
			return <ChatsSection />;
		case "projects":
			return <ProjectsSection projectId={projectId} onProjectChange={(next) => setView({ projectId: next })} />;
		case "open-in":
			return <OpenInSection />;
		case "server":
			return <ServerSection />;
	}
}
