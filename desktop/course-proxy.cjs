'use strict';
// A single purpose, same-origin bridge, not a general network IPC. Credentials
// never enter URLs or the Electron cookie jar. No redirects, no local file paths.
const PREFIX = '/courses/v1/';
async function courseRequest(request, url, packaged) {
  const local = !packaged && (process.env.STYK_BACKGROUND_WINDOW === '1' || process.env.STYK_COURSE_DEMO === '1') && process.env.STYK_COURSE_TEST_ORIGIN;
  const origin = local && /^http:\/\/127\.0\.0\.1:\d+$/.test(local) ? local : 'https://app.stykanimate.com';
  if (!['GET','POST','PUT'].includes(request.method) || !/^\/courses\/v1\/[a-z0-9/-]+$/.test(url.pathname))
    return new Response(null,{status:400});
  const headers = new Headers();
  for (const name of ['authorization','content-type','x-course-version','x-course-name']) {
    const value=request.headers.get(name);
    if(value) headers.set(name,value);
  }
  // Electron's custom-protocol Request exposes upload data as a stream without
  // a guaranteed Content-Length. Bound it before handing the bytes to fetch.
  const chunks = [];
  if(request.method!=='GET'){
    let length=0;
    if(request.body)for await(const chunk of request.body){
      length+=chunk.byteLength;
      if(length>(request.method==='PUT'?33554432:8192))return new Response(null,{status:413});
      chunks.push(chunk);
    }
  }
  try {
    const response=await fetch(origin+url.pathname+url.search,{method:request.method,
      body:chunks.length?new Blob(chunks):undefined,headers,redirect:'error',signal:AbortSignal.timeout(60000)});
    return new Response(response.body,{status:response.status,headers:{
      'Content-Type':response.headers.get('content-type')||'application/octet-stream',
      'Cache-Control':'private, no-store','X-Content-Type-Options':'nosniff',
      'Content-Security-Policy':"default-src 'none'; sandbox",'Cross-Origin-Resource-Policy':'same-origin'}});
  } catch {return Response.json({error:'offline'},{status:503,headers:{'Cache-Control':'no-store'}});}
}
module.exports={courseRequest,PREFIX};
