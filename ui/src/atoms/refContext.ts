// What a reference does where it sits. Outside any handler a click goes to the entity's page.
// The document, the entity view beside it and the System Map's card claim it to select the entity
// where the reader is. A modified click is always the browser's: the page in a new tab.
import { createContext, use } from 'react';

interface RefHandler {
  /** Takes a plain click on a reference to `key`: the link does not navigate. */
  open?: (key: string) => void;
  /** Show the hover peek. Default true. */
  peek?: boolean;
}

const RefContext = createContext<RefHandler>({});
export const RefHandlerProvider = RefContext.Provider;
export const useRefHandler = (): RefHandler => use(RefContext);
