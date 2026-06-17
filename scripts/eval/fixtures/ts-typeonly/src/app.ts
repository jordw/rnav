import type { Settings, Profile } from "./types";

export function run(): number {
    const s: Settings = { name: "x", level: 3, profile: { id: 7 } };
    const p: Profile = s.profile;
    return p.id + s.level;
}
