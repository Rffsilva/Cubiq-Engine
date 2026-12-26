//! Places of generated worlds over MCP: give the rules for villages, roads,
//! rivers and dungeons, find places, check them, and see a map in text.

use rmcp::handler::server::wrapper::Parameters;
use rmcp::{Json, tool, tool_router};
use tokio_util::sync::CancellationToken;
use voxel_api::places::{CheckPlaces, FindPlaces, MapPlaces, PlacesCheck, PlacesFound, PlacesMap, PlacesSet, SetPlaces};

use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[tool_router(router = places_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        name = "places_set",
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false),
        description = "Give the open world rules for villages, roads, rivers, lakes and dungeons. The world generator puts them everywhere, without end and without using any edits; it is the same for every player. Works in worlds of the generators layered, blocks and flat (or give `places` in world_create's params: params.places, or params.land.places for blocks). Replaces the rules the world had; {\"remove\": true} takes them away. The world's own edits stay. Buildings are the project's prefabs (library_add brings houses, wells, stalls, barrels). Example: {\"places\": {\"rivers\": {\"spacing_m\": 500}, \"sites\": [{\"kind\": \"village\", \"spacing_m\": 400, \"radius_m\": 30, \"square\": \"concrete\", \"square_m\": 7, \"path\": \"dirt\", \"names\": [[\"Oak\", \"Mill\"], [\"ford\", \"ham\"]], \"pieces\": [{\"prefabs\": [\"well\"], \"area\": \"centre\"}, {\"prefabs\": [\"cottage\"], \"count\": [4, 7], \"tag\": \"home\"}]}, {\"kind\": \"dungeon\", \"spacing_m\": 700, \"radius_m\": 8, \"dungeon\": {\"rooms\": [6, 10], \"floors\": 2, \"pieces\": [{\"prefabs\": [\"chest\"], \"rooms\": \"last\", \"tag\": \"treasure\"}]}}], \"roads\": {\"material\": \"dirt\"}}}. Returns places_check for the land around the start. The guide's section on places explains every field; generator_list has the schema."
    )]
    async fn places_set(&self, ct: CancellationToken, Parameters(a): Parameters<SetPlaces>) -> Result<Json<PlacesSet>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.places_set(&a)).await
    }

    #[tool(
        name = "places_find",
        annotations(read_only_hint = true, open_world_hint = false),
        description = "The nearest villages, dungeons or other sites the world generator made, or the nearest river, lake or road: {\"at\": [0, 0], \"kind\": \"village\"}. Each has an id (for game.place(id) in scripts), name, style, biome, pos on its ground, distance, where its roads lead and the river beside it. `detail`: true adds every prefab in it with its tag, turn and the spot before its door, and a dungeon's rooms, way in and last room. `style` keeps one style; `within_m` (default 2000, up to 20000) and `limit` (default 5)."
    )]
    async fn places_find(&self, ct: CancellationToken, Parameters(a): Parameters<FindPlaces>) -> Result<Json<PlacesFound>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.places_find(&a)).await
    }

    #[tool(
        name = "places_check",
        annotations(read_only_hint = true, open_world_hint = false),
        description = "Check the generated places of an area (default: 1500 m around the start; at most 5000): how many of each kind and style, how far apart, prefabs that found no room, whether roads join every site and how steep they get, bridges, river length, lakes, and whether one can stand before the doors of the nearest sites. `problems` says in words what to change in the rules. Run it after places_set, and at a spot far out ({\"at\": [8000, -5000]}) to see that the rules hold there too."
    )]
    async fn places_check(&self, ct: CancellationToken, Parameters(a): Parameters<CheckPlaces>) -> Result<Json<PlacesCheck>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.places_check(&a)).await
    }

    #[tool(
        name = "places_map",
        annotations(read_only_hint = true, open_world_hint = false),
        description = "The generated places of an area as a map made of characters, north (-z) at the top: rivers and lakes ~, sea -, roads +, bridges =, a letter for each kind of site, and low, middling and high ground. {\"at\": [0, 0], \"width_m\": 2000, \"columns\": 80}. Quick to read, and works without graphics; render_map shows the land itself."
    )]
    async fn places_map(&self, ct: CancellationToken, Parameters(a): Parameters<MapPlaces>) -> Result<Json<PlacesMap>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.places_map(&a)).await
    }
}
