// Used only on the throwaway source copy. Refuse stale injection points.
import {readFileSync, writeFileSync} from 'node:fs'
import {join} from 'node:path'
import {createHash} from 'node:crypto'

export const endpoint = 'http://localhost:39761'
export const version = '0.3.2'
export const asset = 'huebeat_' + version + '_x64-setup.exe'
export const template = {
  setup: {native:true, audio:true, bridge:'fixture', checked:true, lamps:true, input_label:'fixture'},
  input: {kind:'loopback', device_id:'fixture', channels:null},
  target: {kind:'hue', bridge_id:'fixture', area_id:'fixture'},
  cap:67, low:true, ahead_ms:40, noise_floor_db:null, confirmed:true, blackout:true,
}

export function verifyModel(model, document) {
  for (const file of ['final0.onnx','onnxruntime.dll']) {
    const digest = createHash('sha256').update(readFileSync(join(model,file))).digest('hex')
    if (!document.split('\n').some(line=>line.startsWith('|'+file+'|') && line.includes('|'+digest+'|')))
      throw Error('Unexpected model resource: '+file)
  }
}

export function patch(text, from, to) {
  if (text.split(from).length !== 2) throw Error('Expected one match: '+from)
  return text.replace(from,()=>to)
}

export function instrument(root) {
  const dir=join(root,'app','src-tauri')
  const edit=(file,fn)=>{
    const path=join(dir,file)
    writeFileSync(path,fn(readFileSync(path,'utf8')))
  }
  // NSIS may restart through Explorer, without the shell environment.
  edit('src/lib.rs',t=>patch(t,'pub fn run() {',`pub fn run() {
    std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
        "--remote-debugging-port=39762 --disable-background-timer-throttling");`))
  edit('src/stage/lifecycle.rs',t=>patch(t,'fn begin(self: &Arc<Self>, preview: Option<bool>) -> bool {',`fn begin(self: &Arc<Self>, preview: Option<bool>) -> bool {
        std::fs::write(self.dir.join("ci-began"), b"unexpected start").unwrap();`))
}

// Only the intermediate version has a loopback source and a synthetic end.
// All UI actions after that boundary go through the real update code.
export function intermediate(root) {
  const dir=join(root,'app','src-tauri')
  const saved=new Map()
  const edit=(file,fn)=>{
    const path=join(dir,file)
    const src=readFileSync(path,'utf8')
    saved.set(path,src)
    writeFileSync(path,fn(src))
  }
  edit('tauri.conf.json',t=>patch(t,'"requireSignedVersion": true',
    '"requireSignedVersion": true, "dangerousInsecureTransportProtocol": true'))
  edit('src/stage/setup.rs',t=>patch(t,'Action::CheckUpdate => stage.check_update(app),',`
        Action::Diagnostics => stage.ci_end(),
        Action::CheckUpdate => stage.check_update(app),`))
  edit('src/stage/update.rs',t=>{
    t=patch(t,'https://github.com/udondon1478/huebeat/releases/latest/download/latest.json',endpoint+'/latest.json')
    t=patch(t,'https://github.com/udondon1478/huebeat/releases/download/v{v}/',endpoint+'/v{v}/')
    t=patch(t,'u.verify(&data).ok()?;',`if u.verify(&data).is_err() {
        std::fs::write(std::path::PathBuf::from(std::env::var_os("APPDATA").unwrap())
             .join("pw.hue2.app").join("ci-rejected"),data.len().to_string()).unwrap();
        return None;
    }`)
    return t+`
impl Stage {
    pub(super) fn ci_end(&self) {
        // Model an extra launch of the old binary during the replacement.
        // Keep the installer's own marker untouched.
        let probe = self.dir.join("ci-marker");
        std::fs::write(&probe, "${version}").unwrap();
        assert_eq!(consume(&probe, env!("CARGO_PKG_VERSION")), Launch::Unfinished);
        assert_eq!(consume(&probe, "${version}"), Launch::Updated);
        assert!(!probe.exists());
        let mut s=self.inner.lock().unwrap();
        assert!(s.active.is_none() && !s.delivery.installing);
        s.cancel_update();
        s.delivery.checked=false;
        s.view.screen="ended";
        s.view.restored=true;
        s.view.ended_at+=1;
        s.view.play=Some(PlayView::default());
    }
}
`
  })
  return ()=>{for(const [path,src] of saved)writeFileSync(path,src)}
}
