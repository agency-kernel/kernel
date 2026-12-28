// A session's call page (`video-call@1`, f-video-call), not yet in a tenant: tests add it to oakridge's files, as
// other pages under test are added (test/media-cards.ts). The join call and hosts are oakridge's own (G11).
type Files = any;

export const CALL_PAGE_ID = 'page.call';
export const JOIN_CALL = 'occurrences.join';

export const CALL_NODE = {
  type: 'block',
  id: 'call',
  block: 'video-call@1',
  props: {
    title: 'Video call',
    join: { call: JOIN_CALL, field: 'join_url', args: { id: 'params.id' } },
    hosts: ['video.example.test', '127.0.0.1'],
    board: {
      read: { call: 'occurrences.board' },
      stroke: { call: 'occurrences.board_stroke' },
      clear: { call: 'occurrences.board_clear' },
      drawer: { call: 'occurrences.board_drawer' },
      args: { id: 'params.id' },
    },
    hand: { call: 'occurrences.hand', args: { id: 'params.id' } },
    watch: { call: 'occurrences.watch', args: { id: 'params.id' } },
    guests: { list: { call: 'occurrences.guest_links' }, make: { call: 'occurrences.guest_link_make' }, revoke: { call: 'occurrences.guest_link_revoke' }, args: { id: 'params.id' } },
    rating: { call: 'occurrences.rating', args: { id: 'params.id' } },
    assistant: { call: 'occurrences.assistant', args: { id: 'params.id' } },
    chat: { read: { call: 'occurrences.chat' }, send: { call: 'occurrences.chat_send' }, args: { id: 'params.id' } },
    after_call: {
      route: 'page.report',
      args: { id: 'params.report' },
      label: 'Write the report',
    },
  },
};

export function addCallPage(files: Files) {
  files.pages[CALL_PAGE_ID] = {
    format: 'ui/1',
    id: CALL_PAGE_ID,
    route: '/call',
    title: 'Video call',
    layout: {
      type: 'stack',
      id: 'root',
      children: [structuredClone(CALL_NODE)],
    },
  };
  return files;
}
