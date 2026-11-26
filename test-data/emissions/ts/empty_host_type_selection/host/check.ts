import {
  createApp,
  type AppApply,
  type AppTypeError,
  type AppTypeLambda,
  type AppTypes,
} from "../workdir/out/ts/app.js";

interface Empty extends AppTypeLambda<readonly [unknown]> {
  readonly type: never;
}

type Assert<Valid extends true> = Valid;
type ExplicitApplication = Assert<[AppApply<Empty, readonly [string]>] extends [never] ? true : false>;
type Bindings = { api: { Native: Empty } };
type Rejection = AppTypeError<"binding api.Native resolves to never">;
type CatalogRejectsBinding = Assert<
  [AppTypes<Bindings>] extends [Rejection]
    ? [Rejection] extends [AppTypes<Bindings>] ? true : false
    : false
>;

// @ts-expect-error The selected host constructor resolves to never.
createApp<Bindings>();
