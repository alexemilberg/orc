import type { ButtonHTMLAttributes, ComponentProps } from "react";
import { ChevronDown } from "lucide-react";
import { Popover as PopoverPrimitive } from "radix-ui";

import { cn } from "@/lib/utils";
import { MENU_GHOST_TRIGGER_CHROME } from "./option-menu";

// The option menu's trigger and panel, for a control that is not a list of rows.

export function Popover(props: ComponentProps<typeof PopoverPrimitive.Root>) {
	return <PopoverPrimitive.Root {...props} />;
}

export function PopoverTrigger({ className, children, ...props }: ButtonHTMLAttributes<HTMLButtonElement>) {
	return (
		<PopoverPrimitive.Trigger asChild>
			<button type="button" className={cn("group/popover-trigger", MENU_GHOST_TRIGGER_CHROME, className)} {...props}>
				{children}
				<ChevronDown className="size-icon-sm shrink-0 group-data-[state=open]/popover-trigger:rotate-180" aria-hidden="true" />
			</button>
		</PopoverPrimitive.Trigger>
	);
}

export function PopoverContent({ className, sideOffset = 6, ...props }: ComponentProps<typeof PopoverPrimitive.Content>) {
	return (
		<PopoverPrimitive.Portal>
			<PopoverPrimitive.Content
				sideOffset={sideOffset}
				collisionPadding={16}
				className={cn(
					"z-overlay settings-menu-surface text-xs! outline-none",
					"origin-(--radix-popover-content-transform-origin) data-[state=open]:animate-popover-in data-[state=closed]:animate-popover-out",
					className,
				)}
				{...props}
			/>
		</PopoverPrimitive.Portal>
	);
}
