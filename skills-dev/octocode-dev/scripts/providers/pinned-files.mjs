// A warm file cache can leave a subset of a recorded Commit.file batch.
// Only accept the single-repository query in github/src/content/batch.rs.
// A different selection, a moving ref or a partial answer needs its own recording.
function batch(request) {
  if (
    request?.method !== 'POST' ||
    request.url !== 'https://api.github.com/graphql' ||
    !request.body
  )
    return undefined;
  let body;
  try {
    body = JSON.parse(request.body);
  } catch {
    return undefined;
  }
  const vars = body?.variables;
  if (
    !vars ||
    Object.keys(body).length !== 2 ||
    !/^[0-9a-f]{40}$/.test(vars.c0) ||
    typeof vars.o0 !== 'string' ||
    !vars.o0 ||
    typeof vars.n0 !== 'string' ||
    !vars.n0
  )
    return undefined;
  const aliases = Object.keys(vars)
    .filter(name => /^f\d+$/.test(name))
    .map((_, i) => `f${i}`);
  if (!aliases.length || aliases.length + 3 !== Object.keys(vars).length)
    return undefined;
  const paths = aliases.map(key => vars[key]);
  if (
    paths.some(file => typeof file !== 'string' || !file) ||
    new Set(paths).size !== paths.length
  )
    return undefined;
  const args = aliases.map(key => `$${key}:String!`).join(',');
  const fields = aliases
    .map(
      key =>
        `${key}: file(path:$${key}) { mode type oid object { ... on Blob { oid byteSize isBinary isTruncated text } } }`
    )
    .join(' ');
  if (
    body.query !==
    `query(${args},$o0:String!,$n0:String!,$c0:String!){ r0: repository(owner:$o0,name:$n0){ c0: object(expression:$c0) { ... on Commit { oid ${fields} } } } }`
  )
    return undefined;
  return { paths, owner: vars.o0, repo: vars.n0, commit: vars.c0 };
}

// Never mix recordings. Copy the original TreeEntry objects, reassigning only
// their GraphQL aliases. Validators for the whole response do not apply.
export function pinnedFiles(request, recordings) {
  const wanted = batch(request);
  if (!wanted) return undefined;
  for (const entry of recordings()) {
    if (
      entry?.status !== 200 ||
      !entry.text ||
      entry.request?.signedIn !== request.signedIn ||
      entry.request?.accept !== request.accept
    )
      continue;
    const stored = batch(entry.request);
    if (
      !stored ||
      stored.owner !== wanted.owner ||
      stored.repo !== wanted.repo ||
      stored.commit !== wanted.commit
    )
      continue;
    const indices = wanted.paths.map(file => stored.paths.indexOf(file));
    if (indices.includes(-1)) continue;
    let reply;
    try {
      reply = JSON.parse(entry.text);
    } catch {
      continue;
    }
    const recorded = reply?.data?.r0?.c0;
    if (
      reply?.errors ||
      recorded?.oid !== wanted.commit ||
      indices.some(i => {
        const file = recorded[`f${i}`];
        return (
          !file?.oid ||
          file.type !== 'blob' ||
          file.object?.oid !== file.oid ||
          file.object.isTruncated !== false ||
          file.object.isBinary !== false ||
          typeof file.object.text !== 'string' ||
          Buffer.byteLength(file.object.text) !== file.object.byteSize
        );
      })
    )
      continue;
    const c0 = { oid: recorded.oid };
    indices.forEach((at, i) => {
      c0[`f${i}`] = recorded[`f${at}`];
    });
    return {
      status: 200,
      headers: entry.headers.filter(
        ([key]) => key === 'content-type' || key === 'x-oauth-scopes'
      ),
      text: JSON.stringify({ data: { r0: { c0 } } }),
    };
  }
  return undefined;
}
