import type { Entity } from './schema';

export interface Title {
  text: string;
  mono: boolean;
}

export const titleOf = ({ title }: Pick<Entity, 'title'>): Title => ({ text: title, mono: false });
