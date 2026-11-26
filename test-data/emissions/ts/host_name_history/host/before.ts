import { createApp, type AppHost } from "../workdir/out/ts/app.js";
const host: AppHost = { api: { users_: { echo: () => null } } };
createApp(host).api.users.run();
const older: AppHost = { api: { users: () => null, users_: { echo: () => null } } };
createApp(older).api.users.run();
