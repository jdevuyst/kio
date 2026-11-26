import { createApp } from "../workdir/out/ts/app.js";
const api = createApp({ unused: { observe: () => null } }).api;
api.users.echo();
api.kid.run();
api.kid_();
const value = api.Users.mk();
const unit: null = api.Users.get(value);
void unit;
// @ts-expect-error the withdrawn module's former fallback is free.
api.users_;
