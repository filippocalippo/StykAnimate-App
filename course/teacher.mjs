// Offline provisioning only. Use environment input, not password arguments or source literals.
import {random,verifier} from './secrets.mjs';
const {COURSE_PEPPER, COURSE_TEACHER_PASSWORD} = process.env;
if (!COURSE_TEACHER_PASSWORD || COURSE_TEACHER_PASSWORD.length<20 || COURSE_TEACHER_PASSWORD.length>128 ||
    COURSE_TEACHER_PASSWORD.trim()!==COURSE_TEACHER_PASSWORD || new Set(COURSE_TEACHER_PASSWORD).size<10 ||
    /docente|studente\d*password/i.test(COURSE_TEACHER_PASSWORD))
  throw new Error('Set COURSE_TEACHER_PASSWORD to a unique password-manager value (20–128 characters) in this process only.');
const salt=random(16), digest=await verifier(COURSE_PEPPER,COURSE_TEACHER_PASSWORD,salt);
// Only base64url and a UUID enter this fixed SQL. Rerunning never replaces an existing instructor.
process.stdout.write(`INSERT INTO accounts(id,login,label,role,salt,digest) VALUES ('${crypto.randomUUID()}','docente','Docente','teacher','${salt}','${digest}');\n`);
