import {
  type Bindings, alias, applied, boxed, callback, constructorTypes, envelope,
  keep, other, owner, pair, pkg, recursive, secret, token, wrap, wrapped,
} from "../types/library.mjs";
import {
  create, type Alias, type ExposureApply, type ExposureHostTypes,
  type ExposureTypeLambda, type ExposureTypes,
} from "../workdir/out/ts/exposure.js";
import { create as createOther, type OtherApply } from "./other/out/ts/other.js";

type Catalogue = ExposureTypes<Bindings>;
type Api = Catalogue["api"];
declare const types: Catalogue;
const typed: ExposureTypes.Api.Wrapped<Bindings, string> = wrapped;
const returned: typeof boxed = pkg.api.application([wrapped]);
// @ts-expect-error The wrapper is public but its projection is private.
pkg.api.Wrapped.get(wrapped);
const higher: ExposureTypes.Api.Applied<Bindings, Bindings["api"]["Box"]> = applied;
const container: ExposureTypes.Api.Other<Bindings> = owner;
const child: ExposureTypes.Api.Other.Token<Bindings> = other;
const hidden: ExposureTypes.Detail.Secret<Bindings, string> = secret;
const opened = pkg.api.Envelope.get(envelope).advance<string>();
const next = pkg.api.Recursive.get(recursive);
const root: Api["Root"] = pkg.api.Root.mk(keep(types.api.Root));

const constructors = constructorTypes(types);
type FromConstructor = ExposureApply<ExposureTypeLambda.Api.Wrapped<Bindings>, readonly [string]>;
const fromAlias: ExposureApply<Alias.Constructor<Bindings>, readonly [string]> = typed;
const fromConstructor: FromConstructor = fromAlias;
const fromWitness: ExposureApply<typeof constructors.Wrapped, readonly [string]> = wrapped;
const opaque: Api["Token"] = token;
const first: typeof opaque = pair._0;
const text: ExposureApply<Api["Wrapped"], readonly [string]> = wrapped;
const values: (typeof text)[] = [alias, boxed[0], callback("world"), pair._1, wrap("text")];
const same: typeof other = pkg.api.other.Token.mk();
// @ts-expect-error Different owners have distinct Token declarations.
const crossed: typeof token = other;
// @ts-expect-error A payload does not implement an opaque type.
const forged: typeof wrapped = "text";
// @ts-expect-error The type parameter survives publication.
const erased: typeof wrapped = wrap(42);
// @ts-expect-error The selected constructor retains its payload type.
const incorrect: ExposureApply<typeof constructors.Wrapped, readonly [string]> = wrap(42);
// @ts-expect-error An existential constructor result is distinct from a recursive one.
pkg.api.Envelope.get(recursive);
// @ts-expect-error The private carrier belongs to its exact selected binding map.
const loose: ExposureTypes.Api.Wrapped<any, string> = wrapped;
// @ts-expect-error Inheriting a base constructor is not a valid selection.
const inherited: ExposureTypes.Api.Wrapped<ExposureHostTypes, string> = wrapped;

type Install<F> = { api: { Box: F } };
type ValidPair = ExposureTypeLambda.Api.Pair<Bindings>;
type InvalidPair = ExposureTypeLambda.Api.Pair<any>;
const good: ExposureApply<ValidPair, readonly [string]> = { Pair: "ok" };
const host = { api: { read: () => "ok" } };
create<Install<ValidPair>>(host);
// @ts-expect-error Applying a structural constructor still requires a valid selection.
const unchecked: ExposureApply<InvalidPair, readonly [string]> = good;
// @ts-expect-error An invalid selection cannot become a host type through a constructor.
create<Install<InvalidPair>>(host);
// @ts-expect-error The same selection rule applies to a source alias witness.
create<Install<Alias.Constructor<any>>>(host);

// A second generated package has its own private type identities.
const foreign = createOther<Install<ValidPair>>();
const echoed: { Pair: string } = foreign.api.echo<string>(good);
// @ts-expect-error The second package must reject an invalid constructor too.
const invalid: OtherApply<InvalidPair, readonly [string]> = good;
// @ts-expect-error An invalid witness cannot supply another package's host type.
createOther<Install<InvalidPair>>();
// @ts-expect-error The same restriction applies to alias witnesses.
createOther<Install<Alias.Constructor<any>>>();
