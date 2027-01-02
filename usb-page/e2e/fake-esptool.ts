// Takes the place of src/esptool.ts in the `e2e` build: a board in memory, set by the test in `window.__fake`.
import type { Connect } from '../src/board';
import { FakeBoard, type Fake } from '../test/fake-board';

export interface Setup extends Fake { regions?: [number, number[]][] }

export const connect: Connect = async (_port, log) => {
  const setup = (window as unknown as { __fake: Setup }).__fake;
  log('fake board');
  const board = new FakeBoard(setup);
  for (const [address, bytes] of setup.regions ?? []) board.put(address, new Uint8Array(bytes));
  return board;
};
