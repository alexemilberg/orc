import type { ReactNode } from "react";
import { FilePath } from "./FilePath";

/** The bar over a file: its path, a few facts, and what can be done with it. */
export function FileHeader({ path, info, children }: { path: string; info?: string; children?: ReactNode }) {
	return (
		<div className="flex h-8 shrink-0 items-center gap-3 border-b border-border px-3 text-label text-muted-foreground" title={path}>
			<FilePath path={path} />
			{info ? <span className="shrink-0 tabular-nums">{info}</span> : null}
			{children}
		</div>
	);
}
