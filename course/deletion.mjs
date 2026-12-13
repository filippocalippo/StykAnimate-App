// A student may own an early copy of a group animation. Retire only the
// personal projects, retaining group versions and independently copied bytes.
// Never pass a browser-supplied key or project id to R2.
const personal="SELECT id FROM projects WHERE owner=? AND team='' AND shared=0";
const details=`SELECT a.login,a.label,a.generation,
  (SELECT count(*) FROM projects p WHERE p.owner=a.id AND p.team='' AND p.shared=0) AS files,
  (SELECT count(*) FROM versions v JOIN projects p ON p.id=v.project
   WHERE p.owner=a.id AND p.team='' AND p.shared=0) AS versions,
  (SELECT count(*) FROM file_notes n JOIN projects p ON p.id=n.project
   WHERE p.owner=a.id AND p.team='' AND p.shared=0) +
  (SELECT count(*) FROM projects p WHERE p.owner=a.id AND p.team='' AND p.shared=0 AND p.note IS NOT NULL) AS notes,
  (SELECT count(*) FROM memberships m WHERE m.uid=a.id) AS groups,
  (SELECT count(*) FROM projects p WHERE (p.team<>'' OR p.shared=1) AND
   (p.owner=a.id OR EXISTS(SELECT 1 FROM versions v WHERE v.project=p.id AND v.writer=a.id))) AS retained
  FROM accounts a WHERE a.id=? AND a.role='student'`;

export async function deletion(b,{db,bucket,sql,first,all,ensure,live,key,teacher}){
  const id=b.id;
  ensure(typeof id==='string'&&id.length>0&&id.length<=64);
  if(b.op==='deletionPreview'){
    const preview=await first(details,id);
    ensure(preview,404,'missing');
    return preview;
  }
  const status=async()=>first(`SELECT d.id,d.completed,
    (SELECT count(*) FROM deletion_objects o WHERE o.job=d.job) AS remaining
    FROM student_deletions d WHERE d.id=?`,id);
  if(b.op==='cleanup'){
    const job=await first('SELECT job FROM student_deletions WHERE id=?',id);
    ensure(job,404,'missing');
    return drain({job:job.job,db,bucket,sql,all,status});
  }
  ensure(b.op==='delete'&&b.preview&&typeof b.confirm==='string'&&b.confirm===b.preview.login);
  const completedOrPending=await status();
  if(completedOrPending)return completedOrPending;
  const {login,label,generation,files,versions,notes,groups,retained}=b.preview;
  const counts=[generation,files,versions,notes,groups,retained];
  ensure(counts.every(n=>Number.isSafeInteger(n)&&n>=0)&&typeof label==='string');
  const job=crypto.randomUUID();
  // Only the request that inserted this fresh nonce can change data. Recheck
  // typed identity, account generation, counts and teacher session in the
  // same D1 transaction: a new autosave forces a fresh preview.
  const gate=' AND EXISTS(SELECT 1 FROM student_deletions WHERE job=?)';
  const ifStarted=(query,...args)=>sql(query+gate,...args,job);
  const ops=[
    sql(`INSERT OR IGNORE INTO student_deletions(id,job,number,requested)
      SELECT ?,?,CASE WHEN login GLOB 'studente[0-9]*' AND substr(login,9) NOT GLOB '*[^0-9]*'
        THEN CAST(substr(login,9) AS INTEGER) END,? FROM (${details})
      WHERE login COLLATE BINARY=? AND label=? AND generation=? AND files=? AND versions=?
      AND notes=? AND groups=? AND retained=? AND EXISTS(${live})`,id,job,Date.now(),id,login,label,...counts,key,Date.now()),
    // Never queue a key still shared by a group, exercise or another student.
    ifStarted(`INSERT INTO deletion_objects(job,key)
      SELECT DISTINCT ?,v.key FROM versions v WHERE v.project IN (${personal})
      AND NOT EXISTS(SELECT 1 FROM versions x JOIN projects p ON p.id=x.project
       WHERE x.key=v.key AND (p.owner<>? OR p.team<>'' OR p.shared=1))`,job,id,id),
    ifStarted('UPDATE course_groups SET revision=revision+1 WHERE name IN (SELECT team FROM memberships WHERE uid=?)',id),
    ...['memberships','sessions','temporary_logins','password_setups'].map(table=>ifStarted('DELETE FROM '+table+' WHERE uid=?',id)),
    ...['file_notes','file_previews','versions'].map(table=>ifStarted(`DELETE FROM ${table} WHERE project IN (${personal})`,id)),
    ifStarted("DELETE FROM projects WHERE owner=? AND team='' AND shared=0",id),
    // Surviving course work belongs to the teacher for custodial purposes.
    // Mask authorship rather than crediting it to the teacher. v=0 is the creator.
    ifStarted('INSERT INTO anonymous_credits(project,v) SELECT id,0 FROM projects WHERE owner=?',id),
    ifStarted('INSERT INTO anonymous_credits(project,v) SELECT project,v FROM versions WHERE writer=?',id),
    ifStarted('UPDATE projects SET owner=? WHERE owner=?',teacher,id),
    ifStarted('UPDATE versions SET writer=? WHERE writer=?',teacher,id),
    ifStarted("DELETE FROM accounts WHERE id=? AND role='student'",id),
    sql(`UPDATE student_deletions SET completed=? WHERE job=?
       AND NOT EXISTS(SELECT 1 FROM deletion_objects WHERE job=?)`,Date.now(),job,job)
  ];
  await db.batch(ops);
  const result=await status();
  ensure(result,409,'rosterChanged');
  return result;
}

// D1 -> R2 outbox. Only acknowledge bytes after the bucket confirms the
// operation. A crash before D1 acknowledgement safely repeats the same delete.
// Explicit bounded batches avoid relying on background work or long requests.
export async function drain({job,db,bucket,sql,all,status}){
  const rows=await all(`SELECT key FROM deletion_objects o WHERE job=? AND
    NOT EXISTS(SELECT 1 FROM versions v WHERE v.key=o.key) ORDER BY key LIMIT 100`,job);
  if(rows.length){
    const keys=rows.map(row=>row.key);
    await bucket.delete(keys);
    await db.batch([
      sql('DELETE FROM object_reservations WHERE key IN (SELECT key FROM deletion_objects WHERE job=? AND key IN (SELECT value FROM json_each(?)))',job,JSON.stringify(keys)),
      sql('DELETE FROM deletion_objects WHERE job=? AND key IN (SELECT value FROM json_each(?))',job,JSON.stringify(keys)),
      sql(`UPDATE student_deletions SET completed=? WHERE job=? AND completed IS NULL
        AND NOT EXISTS(SELECT 1 FROM deletion_objects WHERE job=?)`,Date.now(),job,job)
    ]);
  }
  return status();
}
