import { AppRegistry } from 'react-native';
import App from '../App';

document.documentElement.lang = new URLSearchParams(location.search).get('locale') ?? 'en';
AppRegistry.registerComponent('main', () => App);
AppRegistry.runApplication('main', { rootTag: document.getElementById('root') });
