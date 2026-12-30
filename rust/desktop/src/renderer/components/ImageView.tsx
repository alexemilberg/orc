import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Maximize, ZoomIn, ZoomOut } from "lucide-react";
import { nextZoom } from "../lib/file-view";
import { DiffNote } from "./DiffLines";
import { FileHeader } from "./FileHeader";
import { Button } from "./ui/button";

/** The room around a fitted image, on each side. */
const MARGIN = 16;

/**
 * An image in the file tab: fitted to the panel (never enlarged) until the
 * reader zooms, with the buttons, Ctrl and the wheel, or a click for its real size.
 */
export function ImageView({ path, src, size, children }: { path: string; src: string; size?: string; children?: ReactNode }) {
	const [natural, setNatural] = useState<{ width: number; height: number } | null>(null);
	const [failed, setFailed] = useState(false);
	const [box, setBox] = useState<{ width: number; height: number } | null>(null);
	/** null: fitted. */
	const [zoom, setZoom] = useState<number | null>(null);
	const scroller = useRef<HTMLDivElement>(null);

	useEffect(() => setFailed(false), [src]);
	useLayoutEffect(() => {
		const el = scroller.current;
		if (!el) return;
		// The outer size: a scrollbar that comes with zooming must not change the fit.
		const measure = () => setBox({ width: el.offsetWidth, height: el.offsetHeight });
		measure();
		const observer = new ResizeObserver(measure);
		observer.observe(el);
		return () => observer.disconnect();
	}, []);

	const fit = natural && box ? Math.min(1, Math.max(1, box.width - 2 * MARGIN) / natural.width, Math.max(1, box.height - 2 * MARGIN) / natural.height) : 1;
	const scale = zoom ?? fit;
	const step = (direction: 1 | -1) => setZoom(nextZoom(scale, direction));

	const wheel = useRef(step);
	wheel.current = step;
	useEffect(() => {
		const el = scroller.current;
		// React listens passively, which cannot keep the wheel from scrolling too.
		const onWheel = (e: WheelEvent) => {
			if (!e.ctrlKey && !e.metaKey) return;
			e.preventDefault();
			if (e.deltaY) wheel.current(e.deltaY < 0 ? 1 : -1);
		};
		el?.addEventListener("wheel", onWheel, { passive: false });
		return () => el?.removeEventListener("wheel", onWheel);
	}, []);

	const name = path.slice(path.lastIndexOf("/") + 1);
	const ready = natural && !failed;
	return (
		<>
			<FileHeader path={path} info={[ready ? `${natural.width} × ${natural.height}` : null, size].filter(Boolean).join(" · ")}>
				{ready ? (
					<div className="flex shrink-0 items-center gap-0.5">
						<Button variant="quiet" size="icon-xs" aria-label="Zoom out" title="Zoom out" disabled={nextZoom(scale, -1) === scale} onClick={() => step(-1)}>
							<ZoomOut className="size-3.5" />
						</Button>
						<span className="w-[5ch] text-center tabular-nums">{`${Math.round(scale * 100)}%`}</span>
						<Button variant="quiet" size="icon-xs" aria-label="Zoom in" title="Zoom in" disabled={nextZoom(scale, 1) === scale} onClick={() => step(1)}>
							<ZoomIn className="size-3.5" />
						</Button>
						<Button variant="quiet" size="icon-xs" aria-label="Fit to the panel" title="Fit to the panel" aria-pressed={zoom === null} onClick={() => setZoom(null)}>
							<Maximize className="size-3.5" />
						</Button>
					</div>
				) : null}
				{children}
			</FileHeader>
			<div ref={scroller} tabIndex={0} role="region" aria-label="Image" className="flex min-h-0 flex-1 overflow-auto outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset">
				{failed ? (
					<DiffNote>This image could not be drawn. The file may be damaged.</DiffNote>
				) : (
					// Auto margins centre it, and unlike centring let a large one scroll to its start.
					<img
						src={src}
						alt={name}
						draggable={false}
						onLoad={(e) => setNatural({ width: e.currentTarget.naturalWidth || 300, height: e.currentTarget.naturalHeight || 150 })}
						onError={() => setFailed(true)}
						onClick={() => setZoom(zoom === null && fit < 1 ? 1 : null)}
						style={natural ? { width: natural.width * scale, height: natural.height * scale, imageRendering: scale >= 3 ? "pixelated" : undefined } : { visibility: "hidden" }}
						className={`m-auto block max-w-none shrink-0 ${zoom === null ? (fit < 1 ? "cursor-zoom-in" : "") : "cursor-zoom-out"}`}
					/>
				)}
			</div>
		</>
	);
}
