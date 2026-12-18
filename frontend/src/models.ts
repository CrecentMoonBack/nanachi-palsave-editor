export namespace main {
	
	export class CampInfo {
	    index: number;
	    name: string;
	    palCount: number;
	
	    static createFrom(source: any = {}) {
	        return new CampInfo(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.index = source["index"];
	        this.name = source["name"];
	        this.palCount = source["palCount"];
	    }
	}
	export class ItemChoice {
	    id: string;
	    name: string;
	    icon: string;
	
	    static createFrom(source: any = {}) {
	        return new ItemChoice(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.id = source["id"];
	        this.name = source["name"];
	        this.icon = source["icon"];
	    }
	}
	export class ItemInfo {
	    slot: number;
	    itemId: string;
	    name: string;
	    count: number;
	    icon: string;
	
	    static createFrom(source: any = {}) {
	        return new ItemInfo(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.slot = source["slot"];
	        this.itemId = source["itemId"];
	        this.name = source["name"];
	        this.count = source["count"];
	        this.icon = source["icon"];
	    }
	}
	export class PalChoice {
	    id: string;
	    name: string;
	    icon: string;
	    kind: string;
	    elements: string[];
	    partner: string;
	
	    static createFrom(source: any = {}) {
	        return new PalChoice(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.id = source["id"];
	        this.name = source["name"];
	        this.icon = source["icon"];
	        this.kind = source["kind"];
	        this.elements = source["elements"] ?? [];
	        this.partner = source["partner"] ?? "";
	    }
	}
	export class WorkInfo {
	    id: string;
	    name: string;
	    bonus: number;
	    base: number;
	    hasAny: boolean;
	
	    static createFrom(source: any = {}) {
	        return new WorkInfo(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.id = source["id"];
	        this.name = source["name"];
	        this.bonus = source["bonus"];
	        this.base = source["base"];
	        this.hasAny = source["hasAny"];
	    }
	}
	export class SkillInfo {
	    id: string;
	    name: string;
	    nameEn: string;
	    element: string;
	    type: string;
	    power: number;
	    unique: boolean;
	    known: boolean;
	
	    static createFrom(source: any = {}) {
	        return new SkillInfo(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.id = source["id"];
	        this.name = source["name"];
	        this.nameEn = source["nameEn"];
	        this.element = source["element"];
	        this.type = source["type"];
	        this.power = source["power"];
	        this.unique = source["unique"];
	        this.known = source["known"];
	    }
	}
	export class PassiveInfo {
	    id: string;
	    name: string;
	    nameEn: string;
	    desc: string;
	    rank: number;
	    known: boolean;
	
	    static createFrom(source: any = {}) {
	        return new PassiveInfo(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.id = source["id"];
	        this.name = source["name"];
	        this.nameEn = source["nameEn"];
	        this.desc = source["desc"];
	        this.rank = source["rank"];
	        this.known = source["known"];
	    }
	}
	export class PalInfo {
	    instanceId: string;
	    speciesId: string;
	    name: string;
	    nickname: string;
	    isBoss: boolean;
	    gender: string;
	    icon: string;
	    awakened: boolean;
	    level: number;
	    exp: number;
	    rank: number;
	    talentHp: number;
	    talentMelee: number;
	    talentShot: number;
	    talentDefense: number;
	    soulAttack: number;
	    soulDefence: number;
	    soulCraftSpeed: number;
	    soulHp: number;
	    friendship: number;
	    location: string;
	    camp: number;
	    passives: PassiveInfo[];
	    skills: SkillInfo[];
	    work: WorkInfo[];
	
	    static createFrom(source: any = {}) {
	        return new PalInfo(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.instanceId = source["instanceId"];
	        this.speciesId = source["speciesId"];
	        this.name = source["name"];
	        this.nickname = source["nickname"];
	        this.isBoss = source["isBoss"];
	        this.gender = source["gender"];
	        this.icon = source["icon"];
	        this.awakened = source["awakened"];
	        this.level = source["level"];
	        this.exp = source["exp"];
	        this.rank = source["rank"];
	        this.talentHp = source["talentHp"];
	        this.talentMelee = source["talentMelee"];
	        this.talentShot = source["talentShot"];
	        this.talentDefense = source["talentDefense"];
	        this.soulAttack = source["soulAttack"];
	        this.soulDefence = source["soulDefence"];
	        this.soulCraftSpeed = source["soulCraftSpeed"];
	        this.soulHp = source["soulHp"];
	        this.friendship = source["friendship"];
	        this.location = source["location"];
	        this.camp = source["camp"];
	        this.passives = this.convertValues(source["passives"], PassiveInfo);
	        this.skills = this.convertValues(source["skills"], SkillInfo);
	        this.work = this.convertValues(source["work"], WorkInfo);
	    }
	
		convertValues(a: any, classs: any, asMap: boolean = false): any {
		    if (!a) {
		        return a;
		    }
		    if (a.slice && a.map) {
		        return (a as any[]).map(elem => this.convertValues(elem, classs));
		    } else if ("object" === typeof a) {
		        if (asMap) {
		            for (const key of Object.keys(a)) {
		                a[key] = new classs(a[key]);
		            }
		            return a;
		        }
		        return new classs(a);
		    }
		    return a;
		}
	}
	
	export class StatInfo {
	    key: string;
	    name: string;
	    value: number;
	    known: boolean;
	
	    static createFrom(source: any = {}) {
	        return new StatInfo(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.key = source["key"];
	        this.name = source["name"];
	        this.value = source["value"];
	        this.known = source["known"];
	    }
	}
	export class PlayerDetail {
	    uid: string;
	    name: string;
	    level: number;
	    exp: number;
	    unused: number;
	    stats: StatInfo[];
	    ex: StatInfo[];
	
	    static createFrom(source: any = {}) {
	        return new PlayerDetail(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.uid = source["uid"];
	        this.name = source["name"];
	        this.level = source["level"];
	        this.exp = source["exp"];
	        this.unused = source["unused"];
	        this.stats = this.convertValues(source["stats"], StatInfo);
	        this.ex = this.convertValues(source["ex"], StatInfo);
	    }
	
		convertValues(a: any, classs: any, asMap: boolean = false): any {
		    if (!a) {
		        return a;
		    }
		    if (a.slice && a.map) {
		        return (a as any[]).map(elem => this.convertValues(elem, classs));
		    } else if ("object" === typeof a) {
		        if (asMap) {
		            for (const key of Object.keys(a)) {
		                a[key] = new classs(a[key]);
		            }
		            return a;
		        }
		        return new classs(a);
		    }
		    return a;
		}
	}
	export class PlayerInfo {
	    uid: string;
	    name: string;
	    level: number;
	    palCount: number;
	    hasSave: boolean;
	    itemCount: number;
	
	    static createFrom(source: any = {}) {
	        return new PlayerInfo(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.uid = source["uid"];
	        this.name = source["name"];
	        this.level = source["level"];
	        this.palCount = source["palCount"];
	        this.hasSave = source["hasSave"];
	        this.itemCount = source["itemCount"];
	    }
	}
	export class PresetInfo {
	    name: string;
	    passives: PassiveInfo[];
	    stale: boolean;
	
	    static createFrom(source: any = {}) {
	        return new PresetInfo(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.name = source["name"];
	        this.passives = this.convertValues(source["passives"], PassiveInfo);
	        this.stale = source["stale"];
	    }
	
		convertValues(a: any, classs: any, asMap: boolean = false): any {
		    if (!a) {
		        return a;
		    }
		    if (a.slice && a.map) {
		        return (a as any[]).map(elem => this.convertValues(elem, classs));
		    } else if ("object" === typeof a) {
		        if (asMap) {
		            for (const key of Object.keys(a)) {
		                a[key] = new classs(a[key]);
		            }
		            return a;
		        }
		        return new classs(a);
		    }
		    return a;
		}
	}
	export class RelicInfo {
	    key: string;
	    name: string;
	    count: number;
	    known: boolean;
	
	    static createFrom(source: any = {}) {
	        return new RelicInfo(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.key = source["key"];
	        this.name = source["name"];
	        this.count = source["count"];
	        this.known = source["known"];
	    }
	}
	export class SaveInfo {
	    path: string;
	    format: string;
	    engine: string;
	    sizeBytes: number;
	    playerCount: number;
	    palCount: number;
	    itemSlots: number;
	    playerSaves: number;
	
	    static createFrom(source: any = {}) {
	        return new SaveInfo(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.path = source["path"];
	        this.format = source["format"];
	        this.engine = source["engine"];
	        this.sizeBytes = source["sizeBytes"];
	        this.playerCount = source["playerCount"];
	        this.palCount = source["palCount"];
	        this.itemSlots = source["itemSlots"];
	        this.playerSaves = source["playerSaves"];
	    }
	}
	export class SaveResult {
	    backupPath: string;
	    sizeBytes: number;
	    playerSaves: number;
	
	    static createFrom(source: any = {}) {
	        return new SaveResult(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.backupPath = source["backupPath"];
	        this.sizeBytes = source["sizeBytes"];
	        this.playerSaves = source["playerSaves"];
	    }
	}
	
	export class SkillPresetInfo {
	    name: string;
	    skills: SkillInfo[];
	    stale: boolean;
	
	    static createFrom(source: any = {}) {
	        return new SkillPresetInfo(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.name = source["name"];
	        this.skills = this.convertValues(source["skills"], SkillInfo);
	        this.stale = source["stale"];
	    }
	
		convertValues(a: any, classs: any, asMap: boolean = false): any {
		    if (!a) {
		        return a;
		    }
		    if (a.slice && a.map) {
		        return (a as any[]).map(elem => this.convertValues(elem, classs));
		    } else if ("object" === typeof a) {
		        if (asMap) {
		            for (const key of Object.keys(a)) {
		                a[key] = new classs(a[key]);
		            }
		            return a;
		        }
		        return new classs(a);
		    }
		    return a;
		}
	}
	export class SpeciesSummary {
	    speciesId: string;
	    name: string;
	    icon: string;
	    count: number;
	    minLevel: number;
	    maxLevel: number;
	
	    static createFrom(source: any = {}) {
	        return new SpeciesSummary(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.speciesId = source["speciesId"];
	        this.name = source["name"];
	        this.icon = source["icon"];
	        this.count = source["count"];
	        this.minLevel = source["minLevel"];
	        this.maxLevel = source["maxLevel"];
	    }
	}
	
	export class Status {
	    codecOk: boolean;
	    codecError: string;
	    iconsOk: boolean;
	    iconCount: number;
	    saveOpen: boolean;
	    savePath: string;
	    maxPassives: number;
	    maxLevel: number;
	    maxRank: number;
	    maxTalent: number;
	    maxRankBonus: number;
	    maxWork: number;
	    maxFriendship: number;
	
	    static createFrom(source: any = {}) {
	        return new Status(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.codecOk = source["codecOk"];
	        this.codecError = source["codecError"];
	        this.iconsOk = source["iconsOk"];
	        this.iconCount = source["iconCount"];
	        this.saveOpen = source["saveOpen"];
	        this.savePath = source["savePath"];
	        this.maxPassives = source["maxPassives"];
	        this.maxLevel = source["maxLevel"];
	        this.maxRank = source["maxRank"];
	        this.maxTalent = source["maxTalent"];
	        this.maxRankBonus = source["maxRankBonus"];
	        this.maxWork = source["maxWork"];
	        this.maxFriendship = source["maxFriendship"];
	    }
	}
	export class StorageInfo {
	    camp: number;
	    kind: string;
	    containerId: string;
	    items: ItemInfo[];
	
	    static createFrom(source: any = {}) {
	        return new StorageInfo(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.camp = source["camp"];
	        this.kind = source["kind"];
	        this.containerId = source["containerId"];
	        this.items = this.convertValues(source["items"], ItemInfo);
	    }
	
		convertValues(a: any, classs: any, asMap: boolean = false): any {
		    if (!a) {
		        return a;
		    }
		    if (a.slice && a.map) {
		        return (a as any[]).map(elem => this.convertValues(elem, classs));
		    } else if ("object" === typeof a) {
		        if (asMap) {
		            for (const key of Object.keys(a)) {
		                a[key] = new classs(a[key]);
		            }
		            return a;
		        }
		        return new classs(a);
		    }
		    return a;
		}
	}

}

export namespace paldata {
	
	export class WorkSuitability {
	    ID: string;
	    NameKO: string;
	
	    static createFrom(source: any = {}) {
	        return new WorkSuitability(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.ID = source["ID"];
	        this.NameKO = source["NameKO"];
	    }
	}

}

