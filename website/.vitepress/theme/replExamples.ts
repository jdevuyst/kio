export const examples: Record<string, { module: string, fn: string }> = {
  dict:           { module: 'dict',         fn: 'intersection' },
  dyn_load_prime: { module: 'testapi/main', fn: 'serve_with_callbacks' },
  hkt:            { module: 'testapi/main', fn: 'pipeline' },
  list:           { module: 'list',         fn: 'filter' },
  macros:         { module: 'spine_macros', fn: 'fit_mapper_result' },
  optics:         { module: 'optics',       fn: 'compose_lens' },
  option:         { module: 'option',       fn: 'join_options' },
  queue:          { module: 'queue',        fn: 'dequeue' },
  result:         { module: 'result',       fn: 'fold' },
  vec:            { module: 'vec',          fn: 'slice' }
}
