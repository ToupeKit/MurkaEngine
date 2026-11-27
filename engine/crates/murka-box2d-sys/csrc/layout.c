// Sizes and alignments of the Box2D structs that cross the FFI boundary, as the C compiler
// of the current target lays them out. The tests of murka-box2d-sys compare them with the
// Rust bindings, so a wrong layout (for example on 32-bit armv7, where pointers are 4
// bytes) fails a test instead of corrupting memory. Not part of Box2D.

#include <stddef.h>

#include "box2d/box2d.h"

#define MURKA_LAYOUT( T ) \
	{ #T, sizeof( T ), _Alignof( T ) }

typedef struct MurkaLayout
{
	const char* name;
	size_t size;
	size_t align;
} MurkaLayout;

static const MurkaLayout murka_layouts[] = {
	MURKA_LAYOUT( b2WorldId ),
	MURKA_LAYOUT( b2BodyId ),
	MURKA_LAYOUT( b2ShapeId ),
	MURKA_LAYOUT( b2ContactId ),
	MURKA_LAYOUT( b2Vec2 ),
	MURKA_LAYOUT( b2Rot ),
	MURKA_LAYOUT( b2Transform ),
	MURKA_LAYOUT( b2AABB ),
	MURKA_LAYOUT( b2WorldDef ),
	MURKA_LAYOUT( b2BodyDef ),
	MURKA_LAYOUT( b2ShapeDef ),
	MURKA_LAYOUT( b2SurfaceMaterial ),
	MURKA_LAYOUT( b2Filter ),
	MURKA_LAYOUT( b2QueryFilter ),
	MURKA_LAYOUT( b2MotionLocks ),
	MURKA_LAYOUT( b2Circle ),
	MURKA_LAYOUT( b2Capsule ),
	MURKA_LAYOUT( b2Polygon ),
	MURKA_LAYOUT( b2ShapeProxy ),
	MURKA_LAYOUT( b2Manifold ),
	MURKA_LAYOUT( b2ContactData ),
	MURKA_LAYOUT( b2BodyMoveEvent ),
	MURKA_LAYOUT( b2BodyEvents ),
	MURKA_LAYOUT( b2ContactBeginTouchEvent ),
	MURKA_LAYOUT( b2ContactEndTouchEvent ),
	MURKA_LAYOUT( b2ContactHitEvent ),
	MURKA_LAYOUT( b2ContactEvents ),
	MURKA_LAYOUT( b2SensorBeginTouchEvent ),
	MURKA_LAYOUT( b2SensorEndTouchEvent ),
	MURKA_LAYOUT( b2SensorEvents ),
	MURKA_LAYOUT( b2RayResult ),
	MURKA_LAYOUT( b2DebugDraw ),
	MURKA_LAYOUT( b2Version ),
};

// The number of entries of the table below.
size_t murka_b2_layout_count( void )
{
	return sizeof( murka_layouts ) / sizeof( murka_layouts[0] );
}

// Entry `index`: its type name, size and alignment. Returns 0 for an index out of range.
int murka_b2_layout( size_t index, const char** name, size_t* size, size_t* align )
{
	if ( index >= murka_b2_layout_count() )
	{
		return 0;
	}
	*name = murka_layouts[index].name;
	*size = murka_layouts[index].size;
	*align = murka_layouts[index].align;
	return 1;
}
