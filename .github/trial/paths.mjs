import { readFileSync } from 'node:fs'
import { dirname, sep } from 'node:path'

// Check the installed file, including __FILE__ in native dependencies.
const app = readFileSync(process.argv[2])
for (const root of [dirname(process.env.USERPROFILE), process.env.GITHUB_WORKSPACE, process.env.RUNNER_TEMP]) {
  for (const encoding of ['latin1', 'utf16le']) {
    for (const path of [root, root.replaceAll(sep, '/')]) {
      if (app.includes(Buffer.from(path, encoding))) throw Error('Unmapped build path')
    }
  }
}
