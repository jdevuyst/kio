import { createApp, type AppHost } from "../workdir/out/ts/app.js";
const host: AppHost = { api: { users: { echo: () => null } } };
createApp(host).api.users.run();
const older: AppHost = { api: { users_: () => null, users: { echo: () => null } } };
createApp(older).api.users.run();
