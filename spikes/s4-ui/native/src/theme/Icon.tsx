// A registry icon drawn with lucide-react-native, in the theme's text colour unless a colour is given. An unknown name
// draws nothing, as on the web (runtime iconShape). Each entry's component is the Lucide icon icon-names.ts names for it
// (the theme test compares them).
import type { ReactNode } from 'react';
import {
  Archive, ArrowLeft, ArrowRight, Bell, BookOpen, Briefcase, Building, Calendar, ChartColumn, Check, ChevronDown,
  ChevronLeft, ChevronRight, ChevronUp, CircleHelp, Clipboard, Clock, DoorOpen, Download, Ellipsis, Eye, EyeOff,
  FileText, Filter, GraduationCap, Handshake, House, IdCard, Info, Layers, Link, Lock, LogOut, Mail, MapPin, Menu,
  MessageCircle, Monitor, Moon, Network, Pencil, Phone, Plane, Plus, Receipt, Route, School, Search, Settings,
  Shield, Star, Sun, Tag, Trash2, TriangleAlert, Trophy, Upload, User, UserCheck, Users, Video, X, type LucideIcon,
} from 'lucide-react-native';
import { isIconName, type IconName } from './icon-names.ts';
import { useNativeTheme } from './context.tsx';

const ICONS: Record<IconName, LucideIcon> = {
  'route': Route,
  'home-heart': House,
  'calendar': Calendar,
  'chart': ChartColumn,
  'user': User,
  'users': Users,
  'help': CircleHelp,
  'layers': Layers,
  'receipt': Receipt,
  'door': DoorOpen,
  'chat': MessageCircle,
  'settings': Settings,
  'gear': Settings,
  'plus': Plus,
  'home': House,
  'search': Search,
  'filter': Filter,
  'bell': Bell,
  'mail': Mail,
  'phone': Phone,
  'map-pin': MapPin,
  'clock': Clock,
  'check': Check,
  'x': X,
  'chevron-left': ChevronLeft,
  'chevron-right': ChevronRight,
  'chevron-up': ChevronUp,
  'chevron-down': ChevronDown,
  'arrow-left': ArrowLeft,
  'arrow-right': ArrowRight,
  'menu': Menu,
  'more-horizontal': Ellipsis,
  'pencil': Pencil,
  'trash': Trash2,
  'download': Download,
  'upload': Upload,
  'eye': Eye,
  'eye-off': EyeOff,
  'lock': Lock,
  'log-out': LogOut,
  'info': Info,
  'alert-triangle': TriangleAlert,
  'file-text': FileText,
  'building': Building,
  'briefcase': Briefcase,
  'graduation-cap': GraduationCap,
  'book-open': BookOpen,
  'star': Star,
  'user-check': UserCheck,
  'id-card': IdCard,
  'video': Video,
  'hierarchy': Network,
  'plane': Plane,
  'shield': Shield,
  'trophy': Trophy,
  'moon': Moon,
  'sun': Sun,
  'school': School,
  'monitor': Monitor,
  'archive': Archive,
  'handshake': Handshake,
  'link': Link,
  'tag': Tag,
  'clipboard': Clipboard,
};

export function Icon({ name, size = 20, color, label }: { name: string; size?: number; color?: string; label?: string }): ReactNode {
  const theme = useNativeTheme();
  if (!isIconName(name)) return null;
  const C = ICONS[name];
  return <C size={size} color={color ?? (theme.tokens.values['color.text.default'] as string)} strokeWidth={2} aria-hidden={label ? undefined : true} accessibilityLabel={label} />;
}
