import { z } from 'zod';
import { Label, map, role } from '../common.ts';

export const NoticeProps = z.object({ label: Label, tone: role(z.enum(['info', 'warning']), 'tone').optional(), reason: z.object({ code: z.string(), params: map(z.string()) }).optional() }).strict();
