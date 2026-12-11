import { run } from 'casona-plugin'
import { MysaPlugin } from './plugin.js'

const plugin = new MysaPlugin()
plugin.hub = run(plugin, 'mysa', () => plugin.close()).hub
