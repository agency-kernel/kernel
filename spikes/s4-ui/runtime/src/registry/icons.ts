// Icon shapes: a subset of Lucide (lucide-static 0.460.0), one entry per registry name. Generated once from the
// package's icon-nodes.json and kept as data; renderers draw each shape in a 24 x 24 box with the stroke in
// currentColor (2 px, round caps and joins), so the icon takes the surrounding text colour.
//
// Lucide is ISC-licensed; its notice is kept here, as the licence requires:
//
// ISC License
//
// Copyright (c) for portions of Lucide are held by Cole Bemis 2013-2022 as part of Feather (MIT). All other
// copyright (c) for Lucide are held by Lucide Contributors 2022.
//
// Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby
// granted, provided that the above copyright notice and this permission notice appear in all copies.
//
// THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS SOFTWARE INCLUDING ALL
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
// INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN
// AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
// PERFORMANCE OF THIS SOFTWARE.

/** One SVG element of an icon: its tag and attributes. */
export type IconNode = readonly ['path' | 'circle' | 'rect' | 'line' | 'polyline' | 'polygon', Readonly<Record<string, string>>];

const SETTINGS: readonly IconNode[] = [['path', {'d': 'M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z'}], ['circle', {'cx': '12', 'cy': '12', 'r': '3'}]];

/** Registry name -> shape (the Lucide icon it is drawn from in the comment). */
export const ICON_SHAPES: Readonly<Record<string, readonly IconNode[]>> = {
  'route': [['circle', {'cx': '6', 'cy': '19', 'r': '3'}], ['path', {'d': 'M9 19h8.5a3.5 3.5 0 0 0 0-7h-11a3.5 3.5 0 0 1 0-7H15'}], ['circle', {'cx': '18', 'cy': '5', 'r': '3'}]], // route
  'home-heart': [['path', {'d': 'M15 21v-8a1 1 0 0 0-1-1h-4a1 1 0 0 0-1 1v8'}], ['path', {'d': 'M3 10a2 2 0 0 1 .709-1.528l7-5.999a2 2 0 0 1 2.582 0l7 5.999A2 2 0 0 1 21 10v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z'}]], // house
  'calendar': [['path', {'d': 'M8 2v4'}], ['path', {'d': 'M16 2v4'}], ['rect', {'width': '18', 'height': '18', 'x': '3', 'y': '4', 'rx': '2'}], ['path', {'d': 'M3 10h18'}]], // calendar
  'chart': [['path', {'d': 'M3 3v16a2 2 0 0 0 2 2h16'}], ['path', {'d': 'M18 17V9'}], ['path', {'d': 'M13 17V5'}], ['path', {'d': 'M8 17v-3'}]], // chart-column
  'user': [['path', {'d': 'M19 21v-2a4 4 0 0 0-4-4H9a4 4 0 0 0-4 4v2'}], ['circle', {'cx': '12', 'cy': '7', 'r': '4'}]], // user
  'users': [['path', {'d': 'M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2'}], ['circle', {'cx': '9', 'cy': '7', 'r': '4'}], ['path', {'d': 'M22 21v-2a4 4 0 0 0-3-3.87'}], ['path', {'d': 'M16 3.13a4 4 0 0 1 0 7.75'}]], // users
  'help': [['circle', {'cx': '12', 'cy': '12', 'r': '10'}], ['path', {'d': 'M9.09 9a3 3 0 0 1 5.83 1c0 2-3 3-3 3'}], ['path', {'d': 'M12 17h.01'}]], // circle-help
  'layers': [['path', {'d': 'm12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9a1 1 0 0 0 0-1.83Z'}], ['path', {'d': 'm22 17.65-9.17 4.16a2 2 0 0 1-1.66 0L2 17.65'}], ['path', {'d': 'm22 12.65-9.17 4.16a2 2 0 0 1-1.66 0L2 12.65'}]], // layers
  'receipt': [['path', {'d': 'M4 2v20l2-1 2 1 2-1 2 1 2-1 2 1 2-1 2 1V2l-2 1-2-1-2 1-2-1-2 1-2-1-2 1Z'}], ['path', {'d': 'M16 8h-6a2 2 0 1 0 0 4h4a2 2 0 1 1 0 4H8'}], ['path', {'d': 'M12 17.5v-11'}]], // receipt
  'door': [['path', {'d': 'M13 4h3a2 2 0 0 1 2 2v14'}], ['path', {'d': 'M2 20h3'}], ['path', {'d': 'M13 20h9'}], ['path', {'d': 'M10 12v.01'}], ['path', {'d': 'M13 4.562v16.157a1 1 0 0 1-1.242.97L5 20V5.562a2 2 0 0 1 1.515-1.94l4-1A2 2 0 0 1 13 4.561Z'}]], // door-open
  'chat': [['path', {'d': 'M7.9 20A9 9 0 1 0 4 16.1L2 22Z'}]], // message-circle
  'settings': SETTINGS, // settings
  'gear': SETTINGS, // alias of settings
  'plus': [['path', {'d': 'M5 12h14'}], ['path', {'d': 'M12 5v14'}]], // plus
  'home': [['path', {'d': 'M15 21v-8a1 1 0 0 0-1-1h-4a1 1 0 0 0-1 1v8'}], ['path', {'d': 'M3 10a2 2 0 0 1 .709-1.528l7-5.999a2 2 0 0 1 2.582 0l7 5.999A2 2 0 0 1 21 10v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z'}]], // house
  'search': [['circle', {'cx': '11', 'cy': '11', 'r': '8'}], ['path', {'d': 'm21 21-4.3-4.3'}]], // search
  'filter': [['polygon', {'points': '22 3 2 3 10 12.46 10 19 14 21 14 12.46 22 3'}]], // filter
  'bell': [['path', {'d': 'M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9'}], ['path', {'d': 'M10.3 21a1.94 1.94 0 0 0 3.4 0'}]], // bell
  'mail': [['rect', {'width': '20', 'height': '16', 'x': '2', 'y': '4', 'rx': '2'}], ['path', {'d': 'm22 7-8.97 5.7a1.94 1.94 0 0 1-2.06 0L2 7'}]], // mail
  'phone': [['path', {'d': 'M22 16.92v3a2 2 0 0 1-2.18 2 19.79 19.79 0 0 1-8.63-3.07 19.5 19.5 0 0 1-6-6 19.79 19.79 0 0 1-3.07-8.67A2 2 0 0 1 4.11 2h3a2 2 0 0 1 2 1.72 12.84 12.84 0 0 0 .7 2.81 2 2 0 0 1-.45 2.11L8.09 9.91a16 16 0 0 0 6 6l1.27-1.27a2 2 0 0 1 2.11-.45 12.84 12.84 0 0 0 2.81.7A2 2 0 0 1 22 16.92z'}]], // phone
  'map-pin': [['path', {'d': 'M20 10c0 4.993-5.539 10.193-7.399 11.799a1 1 0 0 1-1.202 0C9.539 20.193 4 14.993 4 10a8 8 0 0 1 16 0'}], ['circle', {'cx': '12', 'cy': '10', 'r': '3'}]], // map-pin
  'clock': [['circle', {'cx': '12', 'cy': '12', 'r': '10'}], ['polyline', {'points': '12 6 12 12 16 14'}]], // clock
  'check': [['path', {'d': 'M20 6 9 17l-5-5'}]], // check
  'x': [['path', {'d': 'M18 6 6 18'}], ['path', {'d': 'm6 6 12 12'}]], // x
  'chevron-left': [['path', {'d': 'm15 18-6-6 6-6'}]], // chevron-left
  'chevron-right': [['path', {'d': 'm9 18 6-6-6-6'}]], // chevron-right
  'chevron-up': [['path', {'d': 'm18 15-6-6-6 6'}]], // chevron-up
  'chevron-down': [['path', {'d': 'm6 9 6 6 6-6'}]], // chevron-down
  'arrow-left': [['path', {'d': 'm12 19-7-7 7-7'}], ['path', {'d': 'M19 12H5'}]], // arrow-left
  'arrow-right': [['path', {'d': 'M5 12h14'}], ['path', {'d': 'm12 5 7 7-7 7'}]], // arrow-right
  'menu': [['line', {'x1': '4', 'x2': '20', 'y1': '12', 'y2': '12'}], ['line', {'x1': '4', 'x2': '20', 'y1': '6', 'y2': '6'}], ['line', {'x1': '4', 'x2': '20', 'y1': '18', 'y2': '18'}]], // menu
  'more-horizontal': [['circle', {'cx': '12', 'cy': '12', 'r': '1'}], ['circle', {'cx': '19', 'cy': '12', 'r': '1'}], ['circle', {'cx': '5', 'cy': '12', 'r': '1'}]], // ellipsis
  'pencil': [['path', {'d': 'M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z'}], ['path', {'d': 'm15 5 4 4'}]], // pencil
  'trash': [['path', {'d': 'M3 6h18'}], ['path', {'d': 'M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6'}], ['path', {'d': 'M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2'}], ['line', {'x1': '10', 'x2': '10', 'y1': '11', 'y2': '17'}], ['line', {'x1': '14', 'x2': '14', 'y1': '11', 'y2': '17'}]], // trash-2
  'download': [['path', {'d': 'M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4'}], ['polyline', {'points': '7 10 12 15 17 10'}], ['line', {'x1': '12', 'x2': '12', 'y1': '15', 'y2': '3'}]], // download
  'upload': [['path', {'d': 'M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4'}], ['polyline', {'points': '17 8 12 3 7 8'}], ['line', {'x1': '12', 'x2': '12', 'y1': '3', 'y2': '15'}]], // upload
  'eye': [['path', {'d': 'M2.062 12.348a1 1 0 0 1 0-.696 10.75 10.75 0 0 1 19.876 0 1 1 0 0 1 0 .696 10.75 10.75 0 0 1-19.876 0'}], ['circle', {'cx': '12', 'cy': '12', 'r': '3'}]], // eye
  'eye-off': [['path', {'d': 'M10.733 5.076a10.744 10.744 0 0 1 11.205 6.575 1 1 0 0 1 0 .696 10.747 10.747 0 0 1-1.444 2.49'}], ['path', {'d': 'M14.084 14.158a3 3 0 0 1-4.242-4.242'}], ['path', {'d': 'M17.479 17.499a10.75 10.75 0 0 1-15.417-5.151 1 1 0 0 1 0-.696 10.75 10.75 0 0 1 4.446-5.143'}], ['path', {'d': 'm2 2 20 20'}]], // eye-off
  'lock': [['rect', {'width': '18', 'height': '11', 'x': '3', 'y': '11', 'rx': '2', 'ry': '2'}], ['path', {'d': 'M7 11V7a5 5 0 0 1 10 0v4'}]], // lock
  'log-out': [['path', {'d': 'M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4'}], ['polyline', {'points': '16 17 21 12 16 7'}], ['line', {'x1': '21', 'x2': '9', 'y1': '12', 'y2': '12'}]], // log-out
  'info': [['circle', {'cx': '12', 'cy': '12', 'r': '10'}], ['path', {'d': 'M12 16v-4'}], ['path', {'d': 'M12 8h.01'}]], // info
  'alert-triangle': [['path', {'d': 'm21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3'}], ['path', {'d': 'M12 9v4'}], ['path', {'d': 'M12 17h.01'}]], // triangle-alert
  'file-text': [['path', {'d': 'M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z'}], ['path', {'d': 'M14 2v4a2 2 0 0 0 2 2h4'}], ['path', {'d': 'M10 9H8'}], ['path', {'d': 'M16 13H8'}], ['path', {'d': 'M16 17H8'}]], // file-text
  'building': [['rect', {'width': '16', 'height': '20', 'x': '4', 'y': '2', 'rx': '2', 'ry': '2'}], ['path', {'d': 'M9 22v-4h6v4'}], ['path', {'d': 'M8 6h.01'}], ['path', {'d': 'M16 6h.01'}], ['path', {'d': 'M12 6h.01'}], ['path', {'d': 'M12 10h.01'}], ['path', {'d': 'M12 14h.01'}], ['path', {'d': 'M16 10h.01'}], ['path', {'d': 'M16 14h.01'}], ['path', {'d': 'M8 10h.01'}], ['path', {'d': 'M8 14h.01'}]], // building
  'briefcase': [['path', {'d': 'M16 20V4a2 2 0 0 0-2-2h-4a2 2 0 0 0-2 2v16'}], ['rect', {'width': '20', 'height': '14', 'x': '2', 'y': '6', 'rx': '2'}]], // briefcase
  'graduation-cap': [['path', {'d': 'M21.42 10.922a1 1 0 0 0-.019-1.838L12.83 5.18a2 2 0 0 0-1.66 0L2.6 9.08a1 1 0 0 0 0 1.832l8.57 3.908a2 2 0 0 0 1.66 0z'}], ['path', {'d': 'M22 10v6'}], ['path', {'d': 'M6 12.5V16a6 3 0 0 0 12 0v-3.5'}]], // graduation-cap
  'book-open': [['path', {'d': 'M12 7v14'}], ['path', {'d': 'M3 18a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h5a4 4 0 0 1 4 4 4 4 0 0 1 4-4h5a1 1 0 0 1 1 1v13a1 1 0 0 1-1 1h-6a3 3 0 0 0-3 3 3 3 0 0 0-3-3z'}]], // book-open
  'star': [['path', {'d': 'M11.525 2.295a.53.53 0 0 1 .95 0l2.31 4.679a2.123 2.123 0 0 0 1.595 1.16l5.166.756a.53.53 0 0 1 .294.904l-3.736 3.638a2.123 2.123 0 0 0-.611 1.878l.882 5.14a.53.53 0 0 1-.771.56l-4.618-2.428a2.122 2.122 0 0 0-1.973 0L6.396 21.01a.53.53 0 0 1-.77-.56l.881-5.139a2.122 2.122 0 0 0-.611-1.879L2.16 9.795a.53.53 0 0 1 .294-.906l5.165-.755a2.122 2.122 0 0 0 1.597-1.16z'}]], // star
  'user-check': [['path', {'d': 'M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2'}], ['circle', {'cx': '9', 'cy': '7', 'r': '4'}], ['polyline', {'points': '16 11 18 13 22 9'}]], // user-check
  'id-card': [['path', {'d': 'M16 10h2'}], ['path', {'d': 'M16 14h2'}], ['path', {'d': 'M6.17 15a3 3 0 0 1 5.66 0'}], ['circle', {'cx': '9', 'cy': '11', 'r': '2'}], ['rect', {'x': '2', 'y': '5', 'width': '20', 'height': '14', 'rx': '2'}]], // id-card
  'video': [['path', {'d': 'm16 13 5.223 3.482a.5.5 0 0 0 .777-.416V7.87a.5.5 0 0 0-.752-.432L16 10.5'}], ['rect', {'x': '2', 'y': '6', 'width': '14', 'height': '12', 'rx': '2'}]], // video
  'hierarchy': [['rect', {'x': '16', 'y': '16', 'width': '6', 'height': '6', 'rx': '1'}], ['rect', {'x': '2', 'y': '16', 'width': '6', 'height': '6', 'rx': '1'}], ['rect', {'x': '9', 'y': '2', 'width': '6', 'height': '6', 'rx': '1'}], ['path', {'d': 'M5 16v-3a1 1 0 0 1 1-1h12a1 1 0 0 1 1 1v3'}], ['path', {'d': 'M12 12V8'}]], // network
  'plane': [['path', {'d': 'M17.8 19.2 16 11l3.5-3.5C21 6 21.5 4 21 3c-1-.5-3 0-4.5 1.5L13 8 4.8 6.2c-.5-.1-.9.1-1.1.5l-.3.5c-.2.5-.1 1 .3 1.3L9 12l-2 3H4l-1 1 3 2 2 3 1-1v-3l3-2 3.5 5.3c.3.4.8.5 1.3.3l.5-.2c.4-.3.6-.7.5-1.2z'}]], // plane
  'shield': [['path', {'d': 'M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z'}]], // shield
  'trophy': [['path', {'d': 'M6 9H4.5a2.5 2.5 0 0 1 0-5H6'}], ['path', {'d': 'M18 9h1.5a2.5 2.5 0 0 0 0-5H18'}], ['path', {'d': 'M4 22h16'}], ['path', {'d': 'M10 14.66V17c0 .55-.47.98-.97 1.21C7.85 18.75 7 20.24 7 22'}], ['path', {'d': 'M14 14.66V17c0 .55.47.98.97 1.21C16.15 18.75 17 20.24 17 22'}], ['path', {'d': 'M18 2H6v7a6 6 0 0 0 12 0V2Z'}]], // trophy
  'moon': [['path', {'d': 'M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z'}]], // moon
  'sun': [['circle', {'cx': '12', 'cy': '12', 'r': '4'}], ['path', {'d': 'M12 2v2'}], ['path', {'d': 'M12 20v2'}], ['path', {'d': 'm4.93 4.93 1.41 1.41'}], ['path', {'d': 'm17.66 17.66 1.41 1.41'}], ['path', {'d': 'M2 12h2'}], ['path', {'d': 'M20 12h2'}], ['path', {'d': 'm6.34 17.66-1.41 1.41'}], ['path', {'d': 'm19.07 4.93-1.41 1.41'}]], // sun
  'school': [['path', {'d': 'M14 22v-4a2 2 0 1 0-4 0v4'}], ['path', {'d': 'm18 10 3.447 1.724a1 1 0 0 1 .553.894V20a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2v-7.382a1 1 0 0 1 .553-.894L6 10'}], ['path', {'d': 'M18 5v17'}], ['path', {'d': 'm4 6 7.106-3.553a2 2 0 0 1 1.788 0L20 6'}], ['path', {'d': 'M6 5v17'}], ['circle', {'cx': '12', 'cy': '9', 'r': '2'}]], // school
  'monitor': [['rect', {'width': '20', 'height': '14', 'x': '2', 'y': '3', 'rx': '2'}], ['line', {'x1': '8', 'x2': '16', 'y1': '21', 'y2': '21'}], ['line', {'x1': '12', 'x2': '12', 'y1': '17', 'y2': '21'}]], // monitor
  'archive': [['rect', {'width': '20', 'height': '5', 'x': '2', 'y': '3', 'rx': '1'}], ['path', {'d': 'M4 8v11a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8'}], ['path', {'d': 'M10 12h4'}]], // archive
  'handshake': [['path', {'d': 'm11 17 2 2a1 1 0 1 0 3-3'}], ['path', {'d': 'm14 14 2.5 2.5a1 1 0 1 0 3-3l-3.88-3.88a3 3 0 0 0-4.24 0l-.88.88a1 1 0 1 1-3-3l2.81-2.81a5.79 5.79 0 0 1 7.06-.87l.47.28a2 2 0 0 0 1.42.25L21 4'}], ['path', {'d': 'm21 3 1 11h-2'}], ['path', {'d': 'M3 3 2 14l6.5 6.5a1 1 0 1 0 3-3'}], ['path', {'d': 'M3 4h8'}]], // handshake
  'link': [['path', {'d': 'M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71'}], ['path', {'d': 'M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71'}]], // link
  'tag': [['path', {'d': 'M12.586 2.586A2 2 0 0 0 11.172 2H4a2 2 0 0 0-2 2v7.172a2 2 0 0 0 .586 1.414l8.704 8.704a2.426 2.426 0 0 0 3.42 0l6.58-6.58a2.426 2.426 0 0 0 0-3.42z'}], ['circle', {'cx': '7.5', 'cy': '7.5', 'r': '.5', 'fill': 'currentColor'}]], // tag
  'clipboard': [['rect', {'width': '8', 'height': '4', 'x': '8', 'y': '2', 'rx': '1', 'ry': '1'}], ['path', {'d': 'M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2'}]], // clipboard
  'user-plus': [['path', {'d': 'M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2'}], ['circle', {'cx': '9', 'cy': '7', 'r': '4'}], ['line', {'x1': '19', 'x2': '19', 'y1': '8', 'y2': '14'}], ['line', {'x1': '22', 'x2': '16', 'y1': '11', 'y2': '11'}]], // user-plus
  'user-x': [['path', {'d': 'M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2'}], ['circle', {'cx': '9', 'cy': '7', 'r': '4'}], ['line', {'x1': '17', 'x2': '22', 'y1': '8', 'y2': '13'}], ['line', {'x1': '22', 'x2': '17', 'y1': '8', 'y2': '13'}]], // user-x
  'user-minus': [['path', {'d': 'M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2'}], ['circle', {'cx': '9', 'cy': '7', 'r': '4'}], ['line', {'x1': '22', 'x2': '16', 'y1': '11', 'y2': '11'}]], // user-minus
  'user-search': [['circle', {'cx': '10', 'cy': '7', 'r': '4'}], ['path', {'d': 'M10.3 15H7a4 4 0 0 0-4 4v2'}], ['circle', {'cx': '17', 'cy': '17', 'r': '3'}], ['path', {'d': 'm21 21-1.9-1.9'}]], // user-search
  'user-cog': [['circle', {'cx': '18', 'cy': '15', 'r': '3'}], ['circle', {'cx': '9', 'cy': '7', 'r': '4'}], ['path', {'d': 'M10 15H6a4 4 0 0 0-4 4v2'}], ['path', {'d': 'm21.7 16.4-.9-.3'}], ['path', {'d': 'm15.2 13.9-.9-.3'}], ['path', {'d': 'm16.6 18.7.3-.9'}], ['path', {'d': 'm19.1 12.2.3-.9'}], ['path', {'d': 'm19.6 18.7-.4-1'}], ['path', {'d': 'm16.8 12.3-.4-1'}], ['path', {'d': 'm14.3 16.6 1-.4'}], ['path', {'d': 'm20.7 13.8 1-.4'}]], // user-cog
  'shield-check': [['path', {'d': 'M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z'}], ['path', {'d': 'm9 12 2 2 4-4'}]], // shield-check
  'gauge': [['path', {'d': 'm12 14 4-4'}], ['path', {'d': 'M3.34 19a10 10 0 1 1 17.32 0'}]], // gauge
  'trending-up': [['polyline', {'points': '22 7 13.5 15.5 8.5 10.5 2 17'}], ['polyline', {'points': '16 7 22 7 22 13'}]], // trending-up
  'mars': [['path', {'d': 'M16 3h5v5'}], ['path', {'d': 'm21 3-6.75 6.75'}], ['circle', {'cx': '10', 'cy': '14', 'r': '6'}]], // mars
  'venus': [['path', {'d': 'M12 15v7'}], ['path', {'d': 'M9 19h6'}], ['circle', {'cx': '12', 'cy': '9', 'r': '6'}]], // venus
  'refresh': [['path', {'d': 'M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8'}], ['path', {'d': 'M21 3v5h-5'}], ['path', {'d': 'M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16'}], ['path', {'d': 'M8 16H3v5'}]], // refresh-cw
};

/** The shape of a registry icon, or null for a name outside the registry (a renderer then draws nothing). */
/** G-PCL-6: the registry icon a value -> icon map gives a value (`icon_map` of a pill column); none when the map lacks the
 *  value or names an icon the registry does not have (an unknown name draws nothing, as everywhere). */
export function iconFor(map: unknown, value: unknown): string | null {
  if (!map || typeof map !== 'object' || Array.isArray(map) || value === null || value === undefined) return null;
  const key = String(value);
  const name = Object.hasOwn(map, key) ? (map as Record<string, unknown>)[key] : undefined;
  return typeof name === 'string' && iconShape(name) ? name : null;
}

export function iconShape(name: string): readonly IconNode[] | null {
  return Object.hasOwn(ICON_SHAPES, name) ? ICON_SHAPES[name] : null;
}
