import { createElement } from "react";
import { type ExternalToast, toast as sonner } from "sonner";

const forever = Number.POSITIVE_INFINITY;

/** sonner's toast, except errors stay until closed. */
export const toast = Object.assign((...args: Parameters<typeof sonner>) => sonner(...args), sonner, {
  error: (message: Parameters<typeof sonner.error>[0], data?: ExternalToast) =>
    sonner.error(message, { duration: forever, ...data }),
});

/** A path or command inside a toast description, in the code font. */
export const code = (text: string) => createElement("code", null, text);
