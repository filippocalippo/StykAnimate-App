// The small record tables of a test (tests/engine-owner-small-cache.test.mjs), known to the processes it starts as well.
import {limitRecords} from '../../src/lazy-table.mjs';

let limit = null;
/** How many records the tables of this test hold, or null for the app's own limits. */
export const testRecordLimit = () => limit;
/** Makes every table created from now hold `records` records (`limitRecords`), here and in the processes that replay tapes for this test. */
export function limitTestRecords(records) { limit = records; limitRecords(records); }
