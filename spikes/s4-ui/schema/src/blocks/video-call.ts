// `video-call@1` (f-video-call, G11 follow-up): the call page of one session. Before joining, a camera and microphone
// test on the person's own device (a preview and a level meter, nothing leaves the browser); then the room's link from
// the join route (`join`: a GET call answering an object whose `field` is the URL, so who may join stays the
// server's: a participant inside the join window), opened only when it passes `hosts`; after hanging up, a prompt to
// write the session's report (`after_call`: a page the principal may open). The provider is the kernel's video port;
// the block knows only the link, so a self-hosted provider or the demo machine's fake join page work alike.
// A join call this principal may not make denies the block (no link, no call page); an `after_call` route they may not
// open is dropped and the prompt with it.
import { z } from 'zod';
import { Args, Label, role } from '../common.ts';
import { CallRef, RouteRef } from '../refs.ts';

/** A host the room link may name: a lowercase DNS name (no port, no trailing dot), or the loopback host of a local
 * run (`127.0.0.1`, `localhost`: the demo machine's fake join page, plain http allowed there only). */
export const VIDEO_HOST = /^(?:127\.0\.0\.1|localhost|(?=.{1,253}$)[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?(\.[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?)+)$/;
const FIELD = /^[a-z][a-z0-9_]*$/;
const BoardCall = z.object({ call: CallRef }).strict();

export const VideoCallProps = z
  .object({
    title: Label.optional(),
    /** The read route giving the room link (`occurrences.join`): its path placeholders from `args`. */
    join: z
      .object({
        call: CallRef,
        field: z.string().regex(FIELD),
        args: Args.optional(),
      })
      .strict(),
    /** Hosts the link may name, a subset of the tenant's `link_hosts` (checked at build). */
    hosts: z
      .array(
        role(
          z
            .string()
            .regex(VIDEO_HOST)
            .refine((h) => h === '127.0.0.1' || !/^[\d.]+$/.test(h), 'a host name, or 127.0.0.1'),
          'host',
        ),
      )
      .min(1)
      .max(10),
    /** The session's shared whiteboard in the call (row k-call-whiteboard): the routes that read it and change it, with
     * their path placeholders from `args`. Who draws, clears and chooses who draws is the server's check; a role that
     * may not make one of these calls gets no board. Without it, the call has no board. Each route is named as `call`
     * (the document carries the routes it names so). */
    board: z
      .object({
        read: BoardCall,
        stroke: BoardCall,
        clear: BoardCall,
        drawer: BoardCall,
        args: Args.optional(),
      })
      .strict()
      .optional(),
    /** The route that raises or lowers a hand in the call (row k-call-controls), with its path placeholders. Who may is
     * the server's check (`video.controls.raise_hand`); the join answer says whether this person gets the hand. A role
     * that may not make the call gets no hand button. */
    hand: z.object({ call: CallRef, args: Args.optional() }).strict().optional(),
    /** The route that lets staff watch the call (row k-call-guests), with its path placeholders: shown only to a person
     * the join route gives nothing, and asked only when they choose to watch (each answer with a room is recorded). Who
     * may is the server's check (`video.watch.roles`, staff in scope); a role that may not make the call gets no watch
     * button. */
    watch: z.object({ call: CallRef, args: Args.optional() }).strict().optional(),
    /** An organiser's guest links to the call (row k-call-guests part 3): list, make and revoke, with their path
     * placeholders (revoke's `{link}` is the link's own id). Shown only where the list answers: who organises, and
     * whether guests are on, is the server's check (anyone else: not found); a role that may not make the calls gets
     * no guest links. A made link is shown once, as the guest's address. */
    guests: z
      .object({ list: z.object({ call: CallRef }).strict(), make: z.object({ call: CallRef }).strict(), revoke: z.object({ call: CallRef }).strict(), args: Args.optional() })
      .strict()
      .optional(),
    /** The route that takes how the call went (row k-call-rating), with its path placeholders: asked after hanging up,
     * once, of a person the join answer says to ask (`room.rating`, the server's `video.rating.ways`). A role that may
     * not make the call is not asked. */
    rating: z.object({ call: CallRef, args: Args.optional() }).strict().optional(),
    /** The session assistant's route (f-ai-assistant), with its path placeholders: offered beside the call to a person
     * the join answer offers it (`room.assistant`, the server's `video.assistant.ways` and `ai.features`). A role that
     * may not make the call gets none. */
    assistant: z.object({ call: CallRef, args: Args.optional() }).strict().optional(),
    /** The routes of the call's chat (row k-call-chat-files): read, and send one message, with their path
     * placeholders. Who reads and who writes is the server's check (the people in the call during it; staff who may
     * watch read only; `video.chat.enabled`); a role that may not make the calls gets no chat. */
    chat: z.object({ read: z.object({ call: CallRef }).strict(), send: z.object({ call: CallRef }).strict(), args: Args.optional() }).strict().optional(),
    /** Where the report prompt after hanging up leads (the session's report page). */
    after_call: z.object({ route: RouteRef, args: Args.optional(), label: Label }).strict().optional(),
  })
  .strict();
