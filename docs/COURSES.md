# Private course workspace

The classroom is opt-in. Home, tabs, playback, native Save, recovery and local
files still work without an account. No file is sent when a user opens Home.
The first request is the login they explicitly submit.

## Try it locally, without a Cloudflare account

From a built source checkout (see the [developer setup](../README.md); install
`npm ci` and `npm ci --prefix web` if their dependencies are absent):

```sh
npm run course:demo -- --desktop
```

Choose a **new disposable password** (16–128 characters, hidden) at the terminal
prompt. A separate development desktop profile opens. The terminal prints the
loopback URL to open on this PC in a browser. Use `npm run course:demo` for the
browser alone. Both use the same local Worker, D1 and R2 emulator. No production
bindings, Cloudflare sign-in or public endpoint are necessary.

1. Choose **Home → Join a course / Entra nel corso**. The temporary instructor
   username is `docente`. Enter the password just chosen.
2. Choose **Students → New student**. Use invented details, e.g. a nickname
   and unique user ID. Choose a password or leave it empty to generate one.
   The temporary password is shown once. Hand it out privately; student
   sign-in requires setting a **different personal password** (12–128
   characters) before any files open. See below for supervised bulk setup.
   There is no registration link, email requirement or admin token in the editor.
3. **Groups → +** creates a folder for the students you select. A student can
   belong to several groups. **Manage members** edits this selection inline.
   Sign in as a sample student in the other client. **My files → New animation**
   creates a synced project in the ordinary editor, with existing canvas presets.
   **This computer** opens the familiar local Home and tutorials. On a local
   document, **Save to my files** makes an independent copy. **Upload .styk**
   imports into the current personal or group folder. Neither uploads unrelated
   files. The original file never changes location silently.
4. Save an animation, click its **Saved** badge, and use **Share a copy**.
   Choose the group and create a shared file. Only the copy goes into that
   group; notes and past versions stay on the original. Alternatively, start
   a new animation directly inside the group. A second member can now open
   and edit the same file. Wait for **Saved** before handing off; on another
   computer refresh Home and reopen the saved file to get the newest version.
5. The teacher lands on **All files**. Search or filter by student, group or
   submission. Selecting a student's card opens its inspector, not a writable
   copy. Post a note without waiting for submission, or explicitly make a
   private review copy. Notes are tied to the selected revision, allow line
   breaks and stay in the thread after later saves. In the student's view, a
   message icon opens the notes panel. Use **…** on other cards for details,
   renaming, sharing, history and trash. Restore appends a version.
6. Optional: a teacher can share a personal file via **Share as exercise**,
   with an explicit permission check. This closes its saved course tab; the
   template is read-only until withdrawn. No public links. **Exercises** opens
   a personal copy for the student, or resumes their existing copy. **Submit**
   pins the current revision. Teacher notes default to the live file; choose the
   submitted revision for specific feedback. Later edits do not change that
   submission. A new submission clears the previous submission feedback but
   does not erase the file's thread.
7. Sign out. Sign back in on the other client and open the saved project.
   End the local demo with Ctrl+C after closing the preview windows. **The
   service is temporary: everything in the demo database/bucket disappears
   when it stops.** Never use real credentials or irreplaceable files here.
   A file deliberately downloaded to disk stays there.

## Teacher controls

- **Students → Add multiple students:** enter only the count (1–50). Account
  numbers continue after the highest existing, reserved or retired number:
  ten plus five yields `studente11` to `studente15` for the second batch.
  Overlapping batches reserve separate ranges. A retry in the same panel
  finishes the same batch, without resetting issued accounts. Abandoned
  reservations may leave gaps. Never reuse a retired number.
- **Supervised use only.** A bulk account starts with its username followed by
  `password`. This is intentionally predictable. Someone else could claim an
  unused account first. Create only with the students present, watch them
  complete setup immediately, and suspend or reset unclaimed accounts before
  leaving. For private or remote onboarding use individual, generated temporary
  passwords instead. Do not enrol real students in a public demo.
- Every student row has **Reset password**. Enter a fresh temporary password
  or leave it empty to generate one. Pass it privately, then dismiss the
  receipt. Neither temporary nor permanent passwords can be retrieved.
  Reset invalidates all existing sessions and setup tickets. At the next sign-in
  the student must again replace the temporary password. A setup ticket expires
  in ten minutes, carries no file access and cannot decrypt recovery copies.
  Accounts already present on schema upgrade keep their existing passwords;
  use a teacher reset to require a new choice.
- Students can change their own display name beside their name in Home.
  Sign-in usernames, permissions, file ownership and student IDs never change.
  Check the username, not only the editable label, when identifying a student.
- **Select a student → Suspend access:** immediately revokes the student's
  server sessions and setup tickets, blocking sign-in, saves and downloads.
  Their group membership, saved versions and notes remain. Restore access to
  allow a new login. No remote action can erase an already open offline
  document or downloaded copy on another device.
- **Delete student** is permanent. Check the name, username and counts, then
  type the exact username. This removes the student and their personal course
  files (including trash, notes, thumbnails and history). Changed counts
  require another preview. Team projects and other independent copies stay
  intact. Group membership is removed; the teacher takes custody of retained
  group projects and the former author's credits are anonymized. Text inside
  saved work, other people's notes and local exports are not redacted.
- Private object cleanup is tracked in D1 and retried separately. Shared R2
  objects remain until their last reference goes away. An interrupted purge
  is **not complete**: open **Students → Finish cleanup** and repeat until no
  pending jobs remain. Check private backups, local profiles, and any separate
  retention obligations independently. Unsynced encrypted drafts are *not*
  recoverable via a replacement account: recover pending changes first.

## Visibility and shared school PCs

- One isolated course per Worker/database/private bucket. This is not a public
  user directory, password-reset website, invitation code or multi-school
  account platform. Users need credentials issued directly by the instructor.
- Personal files are visible to their student and the course instructor. A
  group copy is separate and editable by members of that same named group.
  Adding a membership does not end a session. Removing one revokes that student’s sessions; the old group’s files
  stay with that group. Another student's private document is never a direct
  editor save target. Only a teacher can trash or untrash course files, even
  if the student owns the file. This protects class work on shared PCs;
  ordinary local file management is unchanged. History restore appends a version; it does not
  overwrite the historical object. Review copies are personal, too.
- Session bearers live only in renderer memory. The database holds their hashes,
  not usable tokens. A session expires in four hours; changing a password,
  disabling a user or removing a membership invalidates their sessions. Login limits
  per user and network address protect the endpoint; no client-supplied role
  is trusted. Password verifiers use per-user salts, a server HMAC secret and
  PBKDF2-SHA-256 (100,000 iterations). Prefer generated passwords; deliver
  credentials privately and reset them if exposed. No self-service recovery.
- **Sign out before leaving the station.** Course tabs are closed, the local
  session key is forgotten and server revocation is attempted even if the
  network fails. This does not sign a user out of other windows. Explicit local
  exports, material manually copied into local files and saved Library items
  are not deleted. Use managed guest profiles with browser password saving
  disabled, not a shared personal browser profile.
- The normal File → Save and automatic course checkpoints use the existing
  native `.styk` exporter. An idle delay coalesces edits. The worker streams a
  new object to private R2, checks its signature and advances the expected
  revision in a D1 batch. Only a confirmed matching revision clears dirty state.
  A stale writer sees **Keep both** instead of overwriting newer work.
  Quota, network, invalid-file and expired-session errors stay visibly unsaved.
- Unsynced changes block a normal sign-out and tab switch. Retry, export a
  separate copy, or explicitly **Sign out with an encrypted copy**. This last
  option first writes and decrypts a recovery snapshot for the same account
  and verifies the editor still has the same revision. Recovery on the next
  login creates a new project. Browser recovery uses IndexedDB; desktop uses
  origin-private file storage because the app's temporary IndexedDB resets at
  startup. AES-GCM keys are issued only after successful login. No password,
  plaintext project or decryption key is persisted with the failed save.
  This is **not** a server backup or end-to-end encryption. The latest pending
  snapshot per account/profile is a safety net, not simultaneous offline
  editing in several windows. A wiped profile, storage failure, loss of the
  server secret or a crash before a snapshot can still lose an unsynced edit.
  Wait for **Saved** before switching computers. Do not rely on encrypted
  recovery if the lab resets the profile at logout.

## Production preparation (not part of the demo)

The default human-facing URL is the existing editor origin. `course/wrangler.jsonc`
is a **separate** Worker config with a deliberately invalid D1 placeholder.
There is no production deployment or real account in this checkout.

1. Obtain school authorization, choose a minimal roster, document who can read
   work, how passwords are handed out, retention/deletion, recovery and an
   incident contact. Review data locations, service terms and current project
   quotas. Verify the app's own [statistics](STATISTICS.md) settings on lab PCs.
2. Provision an isolated D1 database and a private R2 bucket **with public
   access disabled**. Bind them as `DB` and `FILES`; apply [schema.sql](../course/schema.sql)
   to that database. Back up the DB and bucket first on an existing installation.
   The schema is re-runnable: it preserves old single-group rosters, adds notes,
   thumbnails and group memberships, and rebuilds the logical usage counter.
   Never reuse another project's bucket or enable public R2
   URLs. Set `COURSE_NAME`, the D1 ID, bucket name and an appropriate logical
   `MAX_COURSE_BYTES` (32 MiB to 1 GiB). The sample 1 GiB is a ceiling, not a claim
   about an account or included storage. The UI counts versions, trash and
   logical copies, not the R2 bill.
3. Prepare a random high-entropy secret of at least 32 characters outside this
   repository. Put it in the Worker's [secret binding](https://developers.cloudflare.com/workers/configuration/secrets/)
   `COURSE_PEPPER`, never in `vars`, client code, logs, arguments or a checked-in
   env file. Back it up securely. Supply the same secret and a unique
   `COURSE_TEACHER_PASSWORD` (20–128 characters, at least 10 distinct; use a password manager) to an **offline trusted process**
   through a secret manager, run `node course/teacher.mjs` and use the single
   emitted SQL insert in the intended private database. The output contains
   a salted verifier, not the password. Treat it as sensitive anyway. Unset the
   variables and discard temporary output securely. Rerunning cannot replace
   an existing `docente`. There is no network bootstrap route. Losing or rotating
   the pepper without migrating accounts and recovery keys prevents old logins
   and local draft recovery.
4. Validate in staging. The narrow [Worker route](https://developers.cloudflare.com/workers/configuration/routing/routes/)
   `app.stykanimate.com/courses/v1/*` takes precedence over the existing Custom
   Domain, leaving the static-site config alone. Use TLS, no request-body or
   Authorization logging, no response caching and no public fallback bucket.
   If a different origin is required, review the **fixed** packaged target in
   `desktop/course-proxy.cjs` and update it and the route together. The
   unpackaged development override is restricted to loopback. Browser preview
   domains do not automatically get the production API.
5. Benchmark a real lab sign-in burst and representative file sizes before a
   rollout. Verify the account's [Workers CPU/request limits](https://developers.cloudflare.com/workers/platform/limits/)
   for password derivation, D1 query/write budgets and R2 operation charges.
   Do not weaken password hashing to fit a free tier. Deploy the independent
   Worker and editor builds only with owner approval. Before rollback, finish
   pending saves, preserve the database and bucket together, then remove the
   course route or revert both compatible application builds. Do not delete
   a bucket as part of rollback.

## Scope and maintenance

- Files are capped at 32 MiB each. Home seeks through batches of 200 records
  and renders up to 48 more cards at a time. Only visible/nearby previews are
  fetched after authorization. Latest-revision JPEGs (48 KiB max) live in D1,
  not in the project quota; they are optional and do not acknowledge a save.
  Session-only object URLs are revoked when leaving the browser. Version byte
  totals are maintained on insert/delete rather than rescanned on each save.
  Up to 150 members per group; the last 100 versions and 100 thread notes
  are visible for each project. Designed for one classroom,
  not a high-volume archival service. Group saves use conflict detection, not
  simultaneous live co-editing. An archived file remains recoverable: there is
  no individual permanent-file removal endpoint or timed retention job.
  The teacher-only account deletion described above is a distinct operation.
- A separate D1 ledger caps the installation at 100,000 total billable R2
  request units. The count is cumulative, not reset by a new month or deletion.
  A file read reserves one; an upload reserves two (write plus signature read).
  After 90,000 units new uploads stop, leaving 10,000 units for opening
  and exporting work. No revisions are silently deleted to make room.
  Reservation happens before touching the bucket. The byte limit applies to
  both logical revisions and physical objects, including pending deletions and
  interrupted uploads. Confirmed removal releases bytes, never request units.
  If the limit is reached, keep local copies while the operator checks actual
  usage. Do not reset the meter automatically or assume this protects other
  resources in the same account. Review [R2 pricing](https://developers.cloudflare.com/r2/pricing/)
  and the account's shared allowances before increasing any budget.
- Immutable R2 objects may be referenced by several project/version records.
  Audit orphaned uploads after interrupted writes, and count references before
  removal. Plan backups, quota alerts, a retention policy and a tested purge
  procedure separately before enrolling real students. Do not expose R2
  credentials or a signed read link to the client. The server validates size and
  container marker; normal project validation still happens in the editor.
- `npm run test:course` uses an isolated local Worker and synthetic credentials.
  It exercises server-side roles, batch numbering, forced first login, teacher
  resets, suspension, retried deletion, multi-group changes, direct notes, paging,
  real previews, a second student editing the shared file, template withdrawal, revocation,
  history, submission and stale writes, plus a real browser/Electron round trip,
  deliberate disconnection, encrypted recovery after restart and two concurrent
  browser sessions. `npm run app:bundle` builds the desktop renderer; set
  `STYK_BUNDLE_DIR=build/app` for a bundled desktop smoke. Use `npm run check`,
  `npm run lint`, `npm test`, `npm run web:build` and `npm run web:verify` for
  normal regression checks. Tests never require a Cloudflare login.
- Bindings: [D1 transactional batches](https://developers.cloudflare.com/d1/worker-api/d1-database/),
  [R2 Worker API](https://developers.cloudflare.com/r2/api/workers/workers-api-reference/),
  [Web Crypto](https://developers.cloudflare.com/workers/runtime-apis/web-crypto/).
