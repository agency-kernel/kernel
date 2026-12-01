import { z } from 'zod';
import { Binding } from './binding.ts';

export const MapProps = z.object({ ...Binding, point: z.string(), label: z.string() }).strict();
