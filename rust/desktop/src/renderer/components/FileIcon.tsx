import { memo } from "react";
import { cn } from "@/lib/utils";
import { fileIconName } from "../lib/file-icon";
import { FILE_ICONS } from "../lib/file-icon-data";

const Art = memo(function Art({ icon, className }: { icon: string; className?: string }) {
	const { color, paths } = FILE_ICONS[icon]!;
	return (
		<svg aria-hidden viewBox="0 0 16 16" fill="currentColor" style={{ color }} className={cn("size-4 shrink-0", className)}>
			{paths.map(({ d, opacity, evenOdd }, i) => (
				<path key={i} d={d} opacity={opacity} fillRule={evenOdd ? "evenodd" : undefined} clipRule={evenOdd ? "evenodd" : undefined} />
			))}
		</svg>
	);
});

/** A file's icon by its kind, in its colour; a plain page for a kind without one. */
export function FileIcon({ path, className }: { path: string; className?: string }) {
	return <Art icon={fileIconName(path)} className={className} />;
}

export function FolderIcon({ open, className }: { open: boolean; className?: string }) {
	return <Art icon={open ? "folder-open" : "folder"} className={className} />;
}
