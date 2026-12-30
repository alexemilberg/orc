import { createContext, memo, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import type { Root } from "hast";
import { Image as ImageIcon } from "lucide-react";
import ReactMarkdown, { defaultUrlTransform, type Components, type UrlTransform } from "react-markdown";
import remarkGfm from "remark-gfm";
import { visit } from "unist-util-visit";
import { api } from "../lib/api";
import { dataUrl } from "../lib/attachments";
import { codeBlockInfo, highlightPlugins } from "../lib/code-highlight";
import { codeFileRef, linkFileRef, type FileRef } from "../lib/file-ref";
import { isSvgPath, resolveFromDocument, svgUrl, withFrontMatter } from "../lib/file-view";
import { streamFade } from "../lib/stream-fade";
import { CodeBlock } from "./CodeBlock";
import { Button } from "./ui/button";

/** Opens a file a reply names; null where there is nowhere to show one. */
export const OpenFile = createContext<((ref: FileRef) => void) | null>(null);

/** The file whose markdown is shown, which its links and images start from; null for a reply. */
const Document = createContext<{ sessionId: string; path: string } | null>(null);

function FileButton({ file, open, children }: { file: FileRef; open: (ref: FileRef) => void; children: ReactNode }) {
	return (
		// The button inherits its colour and weight, so the span gives it a markdown link's.
		<span className="chat-file-link">
			<Button type="button" variant="link" className="inline border-0 text-left wrap-anywhere whitespace-normal select-text" title={`Open ${file.path}${file.line ? `:${file.line}` : ""}`} onClick={() => open(file)}>
				{/* Code inside the link is not a second link. */}
				<OpenFile.Provider value={null}>{children}</OpenFile.Provider>
			</Button>
		</span>
	);
}

function MarkdownLink({ href, children }: { href?: string; children?: ReactNode }) {
	const open = useContext(OpenFile);
	const doc = useContext(Document);
	const link = linkFileRef(href);
	const file = link && doc ? { ...link, path: resolveFromDocument(doc.path, link.path) } : link;
	if (file && open) {
		return (
			<FileButton file={file} open={open}>
				{children}
			</FileButton>
		);
	}
	return (
		<a href={href && defaultUrlTransform(href)} target="_blank" rel="noreferrer noopener">
			<OpenFile.Provider value={null}>{children}</OpenFile.Provider>
		</a>
	);
}

/** Inline code that is a file's path opens it. A fence's code never is: it ends in a newline or is highlighted. */
function MarkdownCode({ className, children }: { className?: string; children?: ReactNode }) {
	const open = useContext(OpenFile);
	const code = <code className={className}>{children}</code>;
	const file = open && !className && typeof children === "string" ? codeFileRef(children) : null;
	return file && open ? (
		<FileButton file={file} open={open}>
			{code}
		</FileButton>
	) : (
		code
	);
}

/**
 * A document's image, read from the worktree. One from the web is only named:
 * the app loads nothing from there, and opening a file should not tell anyone.
 */
function MarkdownImage({ src, alt, title }: { src?: string; alt?: string; title?: string }) {
	const doc = useContext(Document);
	const ref = doc && linkFileRef(src);
	const path = doc && ref ? resolveFromDocument(doc.path, ref.path) : null;
	const [url, setUrl] = useState<string | null>(null);
	const sessionId = doc?.sessionId;
	useEffect(() => {
		if (!sessionId || !path) return;
		let live = true;
		void api.readWorkspaceFile(sessionId, path).then((res) => {
			if (!live) return;
			const { image, text } = res.ok ? res.data : {};
			setUrl(image ? dataUrl(image) : text && isSvgPath(path) ? svgUrl(text) : null);
		});
		return () => {
			live = false;
		};
	}, [sessionId, path]);
	if (!doc) return <img src={src} alt={alt} title={title} />;
	if (path && url) return <img src={url} alt={alt} title={title} />;
	return (
		<span title={src} className="inline-flex items-center gap-1 align-middle text-muted-foreground">
			<ImageIcon aria-hidden size={14} className="shrink-0" />
			{alt || "Image"}
		</span>
	);
}

/** The default drops `C:/…`, `file:` and `a.ts:12` as unknown protocols; MarkdownLink opens those itself. */
const urlTransform: UrlTransform = (url, key) => (key === "href" && linkFileRef(url) ? url : defaultUrlTransform(url));

// Constant, so a re-render (every streamed update) keeps links and code
// blocks mounted instead of seeing new component types and remounting them.
const COMPONENTS: Components = {
	a: ({ href, children }) => <MarkdownLink href={href}>{children}</MarkdownLink>,
	code: ({ className, children }) => <MarkdownCode className={className}>{children}</MarkdownCode>,
	img: ({ src, alt, title }) => <MarkdownImage src={typeof src === "string" ? src : undefined} alt={alt} title={title} />,
	pre: ({ node, children }) => {
		const { language, code } = codeBlockInfo(node);
		return (
			<CodeBlock language={language} code={code}>
				<pre>{children}</pre>
			</CodeBlock>
		);
	},
};

const STREAMING_PLUGINS = [...highlightPlugins, streamFade];

/**
 * An assistant reply as GitHub-flavored markdown. Links to files, and inline
 * code that is a file's path, open through `OpenFile`. Other links open in the user's
 * browser (the main process routes `https:` pop-ups there and blocks the
 * rest); raw HTML in the reply is not rendered. Code blocks get a header with
 * their language, wrap and copy; labelled ones are syntax highlighted. While
 * `streaming`, new words fade in (lib/stream-fade).
 */
export const ChatMarkdown = memo(function ChatMarkdown({ text, streaming = false }: { text: string; streaming?: boolean }) {
	return (
		<div className="chat-markdown" data-streaming={streaming || undefined}>
			<ReactMarkdown remarkPlugins={[remarkGfm]} rehypePlugins={streaming ? STREAMING_PLUGINS : highlightPlugins} components={COMPONENTS} urlTransform={urlTransform}>
				{text}
			</ReactMarkdown>
		</div>
	);
});

/** Leaves out HTML comments, which are notes to whoever edits the document. Other HTML shows as text. */
function dropComments() {
	return (tree: Root) => {
		visit(tree, "raw", (node) => {
			node.value = node.value.replace(/<!--[\s\S]*?-->/g, "");
		});
	};
}

const DOCUMENT_PLUGINS = [dropComments, ...highlightPlugins];

/** A markdown file as a page. `path` is the file's, relative to the worktree: its links and images start there. */
export const MarkdownDocument = memo(function MarkdownDocument({ text, sessionId, path, onOpenFile }: { text: string; sessionId: string; path: string; onOpenFile: (ref: FileRef) => void }) {
	const doc = useMemo(() => ({ sessionId, path }), [sessionId, path]);
	return (
		<Document.Provider value={doc}>
			<OpenFile.Provider value={onOpenFile}>
				<div className="chat-markdown markdown-document">
					<ReactMarkdown remarkPlugins={[remarkGfm]} rehypePlugins={DOCUMENT_PLUGINS} components={COMPONENTS} urlTransform={urlTransform}>
						{withFrontMatter(text)}
					</ReactMarkdown>
				</div>
			</OpenFile.Provider>
		</Document.Provider>
	);
});
