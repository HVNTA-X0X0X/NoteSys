// NoteSys <-> iCloud bridge (runs in the browser tab NoteSys opens).
//
// CloudKit JS only exists in browsers, so this page does the iCloud work and NoteSys, listening on
// 127.0.0.1, tells it what to do: list the notes in iCloud, upload one, download one, delete one.
// Notes are stored as records of type "NoteSysNote" in the user's *private* CloudKit database, with the
// .notesysnote file itself as a CKAsset.
//
// The file is also loaded by Node in NoteSys' tests with a fake CloudKit, hence the `deps` argument.
(function (root) {
  'use strict';

  const RECORD_TYPE = 'NoteSysNote';
  const ASSET_FIELD = 'data';

  async function run(deps) {
    const { fetch, CloudKit, base, setStatus } = deps;
    const say = (text, kind) => { try { setStatus && setStatus(text, kind); } catch (e) {} };
    const post = (path, body, type) => fetch(base + path, { method: 'POST', headers: { 'Content-Type': type || 'application/json' }, body: type ? body : JSON.stringify(body) });

    const cfg = await (await fetch(base + 'config')).json();
    CloudKit.configure({
      containers: [{
        containerIdentifier: cfg.container,
        apiTokenAuth: {
          apiToken: cfg.apiToken,
          persist: true,                      // stay signed in across visits
          signInButton: { id: 'apple-sign-in-button', theme: 'black' },
          signOutButton: { id: 'apple-sign-out-button', theme: 'black' },
        },
        environment: cfg.environment || 'development',
      }],
    });
    const container = CloudKit.getDefaultContainer();
    const db = container.privateCloudDatabase;

    // ---- sign in: setUpAuth() answers at once if the user is already signed in; otherwise the
    // sign-in button is shown and whenUserSignsIn() resolves after the user signs in.
    say('Checking your iCloud sign-in...', 'info');
    let user = await container.setUpAuth();
    if (!user) {
      say('Sign in with your Apple ID to connect NoteSys to iCloud.', 'info');
      user = await container.whenUserSignsIn();
    }
    const who = (user && (user.userRecordName || user.emailAddress)) || 'iCloud user';
    await post('state', { signedIn: true, user: who });
    say('Connected to iCloud. Keep this tab open: it is how NoteSys saves your notes to iCloud.', 'ok');

    // ---- helpers
    const fileOf = (r) => ({
      id: r.recordName,
      name: (r.fields.name && r.fields.name.value) || r.recordName,
      size: Number((r.fields.size && r.fields.size.value) || 0),
      modified: new Date((r.modified && r.modified.timestamp) || Date.now()).toISOString(),
      rev: r.recordChangeTag || '',
    });

    async function list() {
      const files = [];
      let response = await db.performQuery({ recordType: RECORD_TYPE }, { desiredKeys: ['name', 'size'] });
      for (;;) {
        if (response.hasErrors) throw new Error(describe(response.errors[0]));
        for (const r of response.records) files.push(fileOf(r));
        if (!response.moreComing || !response.continuationMarker) break;
        response = await db.performQuery(response);
      }
      return { files };
    }

    async function download(args) {
      const response = await db.fetchRecords([args.id], { desiredKeys: [ASSET_FIELD, 'name'] });
      if (response.hasErrors) throw new Error(describe(response.errors[0]));
      const rec = response.records[0];
      const asset = rec && rec.fields[ASSET_FIELD] && rec.fields[ASSET_FIELD].value;
      if (!asset || !asset.downloadURL) throw new Error('the note has no file in iCloud');
      // CloudKit gives a template: the file name replaces ${f}.
      const url = asset.downloadURL.replace('${f}', 'note');
      const res = await fetch(url);
      if (!res.ok) throw new Error('download failed (' + res.status + ')');
      const bytes = await res.arrayBuffer();
      await fetch(base + 'blob/' + args.blob, { method: 'POST', headers: { 'Content-Type': 'application/octet-stream' }, body: bytes });
      return { ok: true };
    }

    async function upload(args) {
      const blob = await (await fetch(base + 'blob/' + args.blob)).arrayBuffer();
      const record = {
        recordType: RECORD_TYPE,
        // updating needs the record's current change tag: iCloud refuses with CONFLICT if it moved on
        ...(args.existingId ? { recordName: args.existingId, recordChangeTag: args.existingRev } : { recordName: args.newId }),
        fields: {
          name: { value: args.name },
          size: { value: blob.byteLength },
          modified: { value: Date.now() },
          [ASSET_FIELD]: { value: new Blob([blob], { type: 'application/octet-stream' }) },
        },
      };
      const response = await db.saveRecords([record]);
      if (response.hasErrors) {
        const e = response.errors[0];
        if (e && e.serverErrorCode === 'CONFLICT') return { conflict: true };
        throw new Error(describe(e));
      }
      const saved = response.records[0];
      if (saved && saved.serverErrorCode) {
        if (saved.serverErrorCode === 'CONFLICT') return { conflict: true };
        throw new Error(describe(saved));
      }
      return { file: fileOf(saved) };
    }

    async function remove(args) {
      const response = await db.deleteRecords([{ recordName: args.id, recordChangeTag: args.rev || undefined }]);
      if (response.hasErrors) throw new Error(describe(response.errors[0]));
      return { ok: true };
    }

    function describe(e) {
      if (!e) return 'unknown iCloud error';
      return [e.serverErrorCode, e.reason || e.message].filter(Boolean).join(': ') || 'iCloud error';
    }

    const handlers = { list, download, upload, delete: remove };

    // ---- the work loop: NoteSys hands out one command at a time
    for (;;) {
      let res;
      try {
        res = await fetch(base + 'poll');
      } catch (e) {
        say('Lost contact with NoteSys. Start the connection again from NoteSys.', 'error');
        return;
      }
      if (res.status === 204) continue;                 // nothing to do right now
      if (res.status === 410) { say('NoteSys closed the connection. You can close this tab.', 'info'); return; }
      if (!res.ok) { await new Promise((r) => setTimeout(r, 1000)); continue; }
      const cmd = await res.json();
      let reply;
      try {
        const h = handlers[cmd.kind];
        reply = h ? await h(cmd.args || {}) : { error: 'unknown command ' + cmd.kind };
      } catch (e) {
        reply = { error: String((e && e.message) || e) };
      }
      await post('reply/' + cmd.id, reply);
    }
  }

  const api = { run, RECORD_TYPE };
  if (typeof module !== 'undefined' && module.exports) module.exports = api;
  else root.NoteSysBridge = api;

  // In the browser: start by itself. cloudkit.js announces itself with the "cloudkitloaded" event.
  if (typeof document !== 'undefined' && typeof window !== 'undefined') {
    const el = document.getElementById('status');
    let started = false;
    const start = () => {
      if (started || !root.CloudKit) return;
      started = true;
      run({
        fetch: window.fetch.bind(window),
        CloudKit: root.CloudKit,
        base: location.pathname.replace(/[^/]*$/, ''),
        setStatus: (t, kind) => { if (el) { el.textContent = t; el.className = kind || ''; } },
      }).catch((e) => { if (el) { el.textContent = 'Could not start: ' + ((e && e.message) || e); el.className = 'error'; } });
    };
    window.addEventListener('cloudkitloaded', start);
    if (root.CloudKit) start();
    setTimeout(() => { if (!started && el) { el.textContent = 'cloudkit.js did not load (is this computer online?).'; el.className = 'error'; } }, 15000);
  }
})(typeof globalThis !== 'undefined' ? globalThis : this);
