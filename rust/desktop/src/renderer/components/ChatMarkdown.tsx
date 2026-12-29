import { createContext, memo, useContext, type ReactNode } from "react";
import ReactMarkdown, { defaultUrlTransform, type Components, type UrlTransform } from "react-markdown";
import remarkGfm from "remark-gfm";
import { codeBlockInfo, highlightPlugins } from "../lib/code-highlight";
import { codeFileRef, linkFileRef, type FileRef } from "../lib/file-ref";
import { streamFade } from "../lib/stream-fade";
import { CodeBlock } from "./CodeBlock";
import { Button } from "./ui/button";

/** Opens a file a reply names; null where there is nowhere to show one. */
export const OpenFile = createContext<((ref: FileRef) => void) | null>(null);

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
	const file = linkFileRef(href);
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

/** The default drops `C:/…`, `file:` and `a.ts:12` as unknown protocols; MarkdownLink opens those itself. */
const urlTransform: UrlTransform = (url, key) => (key === "href" && linkFileRef(url) ? url : defaultUrlTransform(url));

// Constant, so a re-render (every streamed update) keeps links and code
// blocks mounted instead of seeing new component types and remounting them.
const COMPONENTS: Components = {
	a: ({ href, children }) => <MarkdownLink href={href}>{children}</MarkdownLink>,
	code: ({ className, children }) => <MarkdownCode className={className}>{children}</MarkdownCode>,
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
