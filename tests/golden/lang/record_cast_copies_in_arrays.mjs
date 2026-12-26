// Node twin of tests/golden/lang/record_cast_copies_in_arrays.velt.
function rename(u) {
    u.name = u.name.toUpperCase();
}
const mock = {
    name: "a",
    tags: {
        x: "1"
    }
};
const mocks = [
    {
        name: "m",
        tags: {
            y: "2"
        }
    }
];
const team = JSON.parse('{"lead":{"name":"b","tags":{}},"members":[{"name":"c","tags":{"k":"v"}}],"spare":null}');
rename(team.lead);
rename(team.members[0]);
const one = mock;
const many = mocks;
console.log(team.lead.name, team.members[0].name, team.spare === null, one.tags.x, many[0].tags.y);
const bare = {
    lead: mock,
    members: mocks,
    spare: mock
};
console.log(bare.lead.tags.x, bare.members[0].name);
