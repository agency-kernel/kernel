import { FlatList, Pressable, StyleSheet, Text, View } from 'react-native';
import { usePowerSync, useQuery, useStatus } from '@powersync/react';

interface Row {
  id: string;
  title: string;
  starts_at: string;
  status: string;
  notes: string | null;
}

// Reads only the local SQLite database: works offline. Writes go to the upload queue and reach the API on reconnect.
export function OccurrenceList() {
  const status = useStatus();
  const { data, isLoading } = useQuery<Row>(
    'SELECT id, title, starts_at, status, notes FROM occurrences ORDER BY starts_at LIMIT 500',
  );
  const { data: queue } = useQuery<{ n: number }>('SELECT count(*) AS n FROM ps_crud');
  const { data: rejected } = useQuery<{ n: number }>('SELECT count(*) AS n FROM rejected_writes');

  return (
    <View style={styles.root}>
      <Text style={styles.header}>
        {status.connected ? 'Online' : 'Offline'} · {data.length} occurrences · {queue[0]?.n ?? 0} queued ·{' '}
        {rejected[0]?.n ?? 0} rejected
      </Text>
      {isLoading ? <Text>Loading…</Text> : null}
      <FlatList
        data={data}
        keyExtractor={(r) => r.id}
        renderItem={({ item }) => <Item row={item} />}
      />
    </View>
  );
}

function Item({ row }: { row: Row }) {
  return (
    <View style={styles.item}>
      <Text style={styles.title}>{row.title}</Text>
      <Text>
        {row.starts_at} · {row.status}
      </Text>
      {row.notes ? <Text style={styles.notes}>{row.notes}</Text> : null}
      <NoteButton id={row.id} />
    </View>
  );
}

function NoteButton({ id }: { id: string }) {
  const db = usePowerSync();
  return (
    <Pressable
      onPress={() => db.execute('UPDATE occurrences SET notes = ? WHERE id = ?', [`seen ${new Date().toISOString()}`, id])}
    >
      <Text style={styles.link}>Mark seen (queued offline)</Text>
    </Pressable>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, padding: 12 },
  header: { fontWeight: '600', marginBottom: 8 },
  item: { paddingVertical: 8, borderBottomWidth: StyleSheet.hairlineWidth },
  title: { fontWeight: '500' },
  notes: { fontStyle: 'italic' },
  link: { color: '#1a73e8', marginTop: 4 },
});
