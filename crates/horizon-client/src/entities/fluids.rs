//! Dropped-item, experience-orb and armor-stand immersion and currents through the shared vanilla fluid helpers.
use super::{ArmorStand, ExperienceOrb, ItemEntity};
use crate::{
    motion::{FluidResources, FluidTags, LAVA, WATER},
    world::World,
};
use horizon_core::{
    geometry::{Aabb, Direction, Vec3},
    position::BlockPos,
};
use horizon_world::native_load_context::LoopContext;
use horizon_world::{
    entity_fluid::{
        CurrentTarget, EntityFluidInteraction, FluidInteractionWorld, FluidMembership,
        FluidSections, FluidTagId,
    },
    fluid::{FluidHeightWorld, FluidKind, FluidState},
    fluid_flow::FluidFlowWorld,
    registry::BlockStateId,
};
type Error = std::convert::Infallible;
struct EntityFluidWorld<'a> {
    bounds: Aabb,
    position: Vec3,
    eye_y: f64,
    velocity: &'a mut Vec3,
    world: &'a World,
    fluids: &'a FluidResources,
    context: &'a LoopContext,
}
/// `Entity.move`'s fall-reset ray along a move from `from`, up to 8 blocks:
/// `ClipContext.Fluid.WATER` (the water's shape) and
/// `ClipContext.Block.FALLDAMAGE_RESETTING` (a block `tagged` says is a reset
/// block clips as a full block). Both shapes are queried for every visited
/// block, the water's first (its first query fixes the shared cached shape);
/// either one hitting ends the ray.
pub fn fall_reset_hit(
    context: &LoopContext,
    world: &World,
    fluids: &FluidResources,
    tagged: impl Fn(BlockPos) -> bool,
    from: Vec3,
    moved: Vec3,
) -> bool {
    let to = from.add_vector(moved.normalize().scale(moved.length().min(8.0)));
    let hit = horizon_core::geometry::traverse_blocks(from, to, 1_000_000, |p| {
        let water = water_clip(context, world, fluids, from, to, p);
        let reset = tagged(p)
            && horizon_core::geometry::VoxelShape::block()
                .clip(from, to, p)
                .is_some();
        (water || reset).then_some(())
    });
    matches!(hit, Ok(Some(())))
}
/// `ClipContext.Fluid.WATER` in a fall-reset ray through `p`: the water's
/// shape from the shared `FlowingFluid.shapes` cache (the first query of a
/// fluid state fixes its height), as the player's own ray reads it.
pub fn water_clip(
    context: &LoopContext,
    world: &World,
    fluids: &FluidResources,
    from: Vec3,
    to: Vec3,
    p: BlockPos,
) -> bool {
    let state = fluids.fluid(world.block(p.x, p.y, p.z));
    if !matches!(state.kind(), FluidKind::Water | FluidKind::FlowingWater) {
        return false;
    }
    let mut velocity = Vec3::ZERO;
    let mut scene = EntityFluidWorld {
        bounds: Aabb::new(from, from),
        position: from,
        eye_y: from.y,
        velocity: &mut velocity,
        world,
        fluids,
        context,
    };
    let Ok(mut shapes) = fluids.shapes.lock() else {
        return false;
    };
    shapes
        .shape(&mut scene, state, p)
        .is_ok_and(|shape| shape.clip(from, to, p).is_some())
}
/// `Entity.baseTick`'s fluid step for an entity that is pushed by fluid: its
/// immersion heights, then the current of each fluid it sits in, added to
/// `velocity` with vanilla's scales (water 0.014, lava 0.007 fast or
/// 0.0023333 slow). Items, experience orbs and armour stands call it for themselves; a boat
/// calls it from its own tick, before `floatBoat` scales the velocity.
pub fn update_entity_fluids(
    bounds: Aabb,
    position: Vec3,
    eye_y: f64,
    velocity: &mut Vec3,
    world: &World,
    fluids: &FluidResources,
    context: &LoopContext,
) -> (f64, f64, bool) {
    let mut interaction = EntityFluidInteraction::new([WATER, LAVA]);
    let mut scene = EntityFluidWorld {
        bounds,
        position,
        eye_y,
        velocity,
        world,
        fluids,
        context,
    };
    if interaction.update(&mut scene, false, 4096).is_err() {
        return (0.0, 0.0, false);
    }
    let water_height = interaction.fluid_height(&scene, WATER);
    let lava_height = interaction.fluid_height(&scene, LAVA);
    // `updateFluidOnEyes`'s answer, kept by the interaction's trackers:
    // whether the entity's eye is inside the water it scanned.
    let eye_in_water = interaction.is_eye_in_fluid(&FluidTags, WATER);
    let _ = interaction.apply_current(&mut scene, WATER, 0.014);
    let _ = interaction.apply_current(
        &mut scene,
        LAVA,
        if world.fast_lava {
            0.007
        } else {
            0.0023333333333333335
        },
    );
    (water_height, lava_height, eye_in_water)
}
impl ItemEntity {
    /// `Entity.getEyeY` of an item (eye height 0.2125), where
    /// `updateFluidHeightAndDoFluidPushing` reads the fluid.
    pub fn fluid_eye_y(&self) -> f64 {
        self.position.y + f64::from(0.2125f32)
    }
    /// The fluid push as the game runs it, for the unit tests.
    #[cfg(test)]
    pub(super) fn update_fluids(
        &mut self,
        world: &World,
        fluids: &FluidResources,
        context: &LoopContext,
    ) -> (f64, f64) {
        let (bounds, at, eye) = (self.bounds(), self.position, self.fluid_eye_y());
        let (water, lava, _) =
            update_entity_fluids(bounds, at, eye, &mut self.velocity, world, fluids, context);
        (water, lava)
    }
}
impl ExperienceOrb {
    /// `Entity.updateFluidInteraction`: refreshes fluid immersion over the
    /// orb's box and pushes its velocity by any water or lava current; water
    /// resets its fall, and `Entity.baseTick` halves it in lava (`isInLava`
    /// is false on the orb's first tick, `Entity.firstTick`). Answers
    /// `isEyeInFluid(FluidTags.WATER)` for the eye the scan reads, `0.425`
    /// above the orb's feet, `isInWater`, and `isInLava` (before
    /// `Entity.firstTick` is taken into account).
    pub fn update_fluids(
        &mut self,
        world: &World,
        fluids: &FluidResources,
        context: &LoopContext,
    ) -> (bool, bool, bool) {
        let (water, lava, eye) = update_entity_fluids(
            self.bounds(),
            self.position,
            self.position.y + f64::from(0.425f32),
            &mut self.velocity,
            world,
            fluids,
            context,
        );
        if water > 0.0 {
            self.fall_distance = 0.0;
        }
        // `tick_among` counts this tick first: `tickCount` is 1 on the first.
        if lava > 0.0 && self.ticks > 1 {
            self.fall_distance *= 0.5;
        }
        (eye, water > 0.0, lava > 0.0)
    }
}
impl ArmorStand {
    /// `Entity.getEyeY` of a stand: its eye height by size.
    pub fn fluid_eye_y(&self) -> f64 {
        let eye = if self.small {
            f64::from(0.9875f32 * 0.9)
        } else {
            f64::from(1.7775f32)
        };
        self.position.y + eye
    }
    /// The fluid push as the game runs it, for the unit tests: whether the
    /// stand is in water (`isInWater`).
    #[cfg(test)]
    pub fn update_fluids(
        &mut self,
        world: &World,
        fluids: &FluidResources,
        context: &LoopContext,
    ) -> bool {
        use crate::entity_rules::EntityRules;
        if !self.is_pushed_by_fluid() {
            return false;
        }
        let (bounds, at, eye) = (self.bounds(), self.position, self.fluid_eye_y());
        update_entity_fluids(bounds, at, eye, &mut self.velocity, world, fluids, context).0 > 0.0
    }
}
impl FluidMembership for EntityFluidWorld<'_> {
    fn fluid_in_tag(&self, kind: FluidKind, tag: FluidTagId) -> bool {
        FluidTags.fluid_in_tag(kind, tag)
    }
}
impl CurrentTarget for EntityFluidWorld<'_> {
    type Error = Error;
    fn is_player_class(&self) -> bool {
        false
    }
    fn velocity(&mut self) -> Result<Vec3, Error> {
        Ok(*self.velocity)
    }
    fn add_delta_movement(&mut self, delta: Vec3) -> Result<(), Error> {
        let v = *self.velocity;
        let sum = Vec3::new(v.x + delta.x, v.y + delta.y, v.z + delta.z);
        if delta.is_finite() && sum.is_finite() {
            *self.velocity = sum;
        }
        Ok(())
    }
}
impl FluidInteractionWorld for EntityFluidWorld<'_> {
    type Error = Error;
    type Chunk = ();
    fn interaction_box(&mut self) -> Result<Option<Aabb>, Error> {
        Ok(Some(self.bounds.deflate(Vec3::new(0.001, 0.001, 0.001))))
    }
    fn loaded_chunk(&mut self, x: i32, z: i32) -> Result<Option<()>, Error> {
        Ok(self.world.chunks.contains_key(&(x, z)).then_some(()))
    }
    fn chunk_sections(&mut self, _: ()) -> Result<FluidSections<'_>, Error> {
        let layout = self.world.layout();
        Ok(FluidSections {
            minimum_section_y: layout.min_y() >> 4,
            has_fluid: crate::chunk::every_section(layout),
        })
    }
    fn bounding_box_min_y(&self) -> f64 {
        self.position.y
    }
    fn block_x(&self) -> i32 {
        self.position.x.floor() as i32
    }
    fn eye_y(&mut self) -> Result<f64, Error> {
        Ok(self.eye_y)
    }
    fn block_z(&self) -> i32 {
        self.position.z.floor() as i32
    }
    fn fluid_state(&mut self, p: BlockPos) -> Result<FluidState, Error> {
        Ok(self.fluids.fluid(self.world.block(p.x, p.y, p.z)))
    }
    fn fluid_height(&mut self, f: FluidState, p: BlockPos) -> Result<f32, Error> {
        f.height_at(self, [p.x, p.y, p.z])
    }
    fn camera_height(&mut self, f: FluidState, p: BlockPos) -> Result<f32, Error> {
        f.camera_height_at(self, [p.x, p.y, p.z])
    }
    fn flow(&mut self, f: FluidState, p: BlockPos) -> Result<Vec3, Error> {
        crate::motion::pushing_flow(
            self.context,
            &mut FlowLevel {
                world: self.world,
                fluids: self.fluids,
            },
            f,
            p,
        )
    }
}
impl FluidHeightWorld for EntityFluidWorld<'_> {
    type Error = Error;
    fn fluid(&mut self, p: [i32; 3]) -> Result<FluidState, Error> {
        Ok(self.fluids.fluid(self.world.block(p[0], p[1], p[2])))
    }
    fn sturdy_down(&mut self, p: [i32; 3]) -> Result<bool, Error> {
        let state = self.world.block(p[0], p[1], p[2]);
        Ok(self.fluids.sturdy(state, Direction::Down))
    }
}
/// `FluidState.getFlow` at `pos` as it pushes an entity there: vanilla's vector, then the
/// `fluid_flow` hook. Zero where no fluid flows.
pub fn fluid_flow(
    world: &World,
    fluids: &FluidResources,
    context: &LoopContext,
    pos: BlockPos,
) -> Vec3 {
    let state = fluids.fluid(world.block(pos.x, pos.y, pos.z));
    let Ok(flow) =
        crate::motion::pushing_flow(context, &mut FlowLevel { world, fluids }, state, pos);
    flow
}
/// The blocks a current reads, from a loaded world.
struct FlowLevel<'a> {
    world: &'a World,
    fluids: &'a FluidResources,
}
impl FluidFlowWorld for FlowLevel<'_> {
    type Error = Error;
    type Block = BlockStateId;
    fn fluid(&mut self, p: BlockPos) -> Result<FluidState, Error> {
        Ok(self.fluids.fluid(self.world.block(p.x, p.y, p.z)))
    }
    fn block(&mut self, p: BlockPos) -> Result<BlockStateId, Error> {
        Ok(self.world.block(p.x, p.y, p.z))
    }
    fn blocks_fluid_flow(&self, s: BlockStateId) -> bool {
        self.fluids.blocks_flow(s)
    }
    fn is_ice_class(&self, s: BlockStateId) -> bool {
        self.fluids.ice(s)
    }
    fn is_face_sturdy(
        &mut self,
        s: BlockStateId,
        _: BlockPos,
        d: Direction,
    ) -> Result<bool, Error> {
        Ok(self.fluids.sturdy(s, d))
    }
}

#[cfg(test)]
mod tests {}
