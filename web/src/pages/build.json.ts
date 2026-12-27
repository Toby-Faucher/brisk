// The build id of the pages served beside this file. An open tab compares it with its own (state/update.ts).
export const GET = () => Response.json({ build: __BRISK_BUILD__ });
