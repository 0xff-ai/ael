// What a reference does where it sits. Outside any handler a click goes to the entity's page.
// The document claims the click to unfold the entity in place (and turns the hover peek off,
// its margin showing what the pointer is on); the margin and the System Map's card claim it to
// move the reader's place. A modified click is always the browser's: the page in a new tab.
import { createContext, use } from 'react';

export interface RefHandler {
  /** A plain click on a reference to `key`: true when handled here (the link does not navigate). */
  open?: (key: string) => boolean;
  /** Whether `key` stands unfolded here (the reference is a disclosure). */
  isOpen?: (key: string) => boolean | undefined;
  /** Show the hover peek. Default true. */
  peek?: boolean;
}

const RefContext = createContext<RefHandler>({});
export const RefHandlerProvider = RefContext.Provider;
export const useRefHandler = (): RefHandler => use(RefContext);
