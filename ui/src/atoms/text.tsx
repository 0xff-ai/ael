import type { ReactNode } from 'react';

interface TextProps {
  children: ReactNode;
  className?: string;
}

const join = (role: string, className: string | undefined) =>
  className === undefined ? role : `${role} ${className}`;

/** Section and field captions: `t-section`. */
export const SectionLabel = ({ children, className }: TextProps) => (
  <span className={join('t-section', className)}>{children}</span>
);

/** Identifiers, enum values, paths: `t-mono`. */
export const Mono = ({ children, className }: TextProps) => (
  <span className={join('t-mono', className)}>{children}</span>
);

/** Secondary annotations: `t-note`. */
export const Note = ({ children, className }: TextProps) => (
  <span className={join('t-note', className)}>{children}</span>
);
