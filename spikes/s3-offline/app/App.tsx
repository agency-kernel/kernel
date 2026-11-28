import { useEffect, useState } from 'react';
import { SafeAreaView, StyleSheet, Text } from 'react-native';
import { StatusBar } from 'expo-status-bar';
import { PowerSyncContext } from '@powersync/react';
import { connect, db } from './src/powersync';
import { OccurrenceList } from './src/OccurrenceList';

export default function App() {
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    connect().catch((e: unknown) => setError(String(e)));
  }, []);
  return (
    <PowerSyncContext.Provider value={db}>
      <SafeAreaView style={styles.root}>
        {error ? <Text style={styles.error}>{error}</Text> : null}
        <OccurrenceList />
        <StatusBar style="auto" />
      </SafeAreaView>
    </PowerSyncContext.Provider>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1 },
  error: { color: '#b00020', padding: 12 },
});
