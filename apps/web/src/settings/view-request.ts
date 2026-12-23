import { createIsomorphicFn } from "@tanstack/react-start";
import { getCookie } from "@tanstack/react-start/server";
import { type Choices, parseChoices } from "@zack/core/view";
import { keptChoices, viewCookie } from "./view";

/** The device's choices for this request; in the browser, what it kept. */
export const requestChoices = createIsomorphicFn()
  .server((): Choices => parseChoices(getCookie(viewCookie)))
  .client((): Choices => keptChoices());
