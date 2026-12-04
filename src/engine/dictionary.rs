//! Built-in offline English word dictionary with rule-based lemmatization and prefix search.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictEntry {
    pub headword: &'static str,
    pub pos: &'static str,
    pub definition: &'static str,
}

/// Embedded compact lexicon: `word|pos|definition` lines compiled into the binary for instant zero-I/O lookup.
const RAW_LEXICON: &str = "\
abstract|n.|a brief summary of a research article, thesis, or document; adj. theoretical rather than concrete
acceleration|n.|rate of change of velocity with respect to time
accuracy|n.|closeness of a measured value to a true or accepted value
acid|n.|a substance that donates protons or accepts electron pairs; pH below 7
acquisition|n.|the act of obtaining or acquiring knowledge, assets, or data
activation|n.|the process of making a system, receptor, or neural unit active
adaptation|n.|adjustment to environmental or operational conditions
adhesion|n.|the tendency of dissimilar surfaces or particles to cling together
adjacent|adj.|next to or adjoining something else
adverb|n.|a word that modifies a verb, adjective, or other adverb
algorithm|n.|a finite step-by-step procedure for solving a problem or computing a value
alignment|n.|arrangement in a straight line or proper relative position
alkali|n.|a water-soluble base that yields hydroxide ions in solution
allocation|n.|assignment of resources, memory, or time to a task
alloy|n.|a metallic substance made by combining two or more elements
alpha|n.|the first letter of the Greek alphabet; often denotes an initial parameter or angle
altitude|n.|vertical height above a reference datum or base line
ambiguity|n.|the quality of having more than one possible interpretation
amplitude|n.|the maximum extent of a periodic vibration or wave from equilibrium
analog|adj.|represented by a continuously variable physical quantity
analysis|n.|detailed examination of the elements or structure of something
anchor|n.|a fixed reference point used to hold or align objects
angle|n.|the figure formed by two rays sharing a common vertex, measured in degrees or radians
annotate|v.|to add explanatory notes, highlights, or commentary to text or drawings
annotation|n.|a note, markup, or diagram added to a document or page
anode|n.|the electrode where conventional current enters or oxidation occurs
anomaly|n.|a deviation from a standard, rule, or expected pattern
aperture|n.|an opening through which light or radiation passes
apex|n.|the highest point or vertex of a geometric figure
apparatus|n.|equipment or instruments assembled for a specific scientific purpose
append|v.|to add onto the end of a document, list, or sequence
application|n.|a software program or practical use of a theoretical principle
approximate|v.|to estimate close to an exact value; adj. nearly exact
arc|n.|a smooth connected segment of a curve or circle circumference
archive|n.|a compressed collection of documents and assets preserved together
area|n.|the two-dimensional extent of a surface measured in square units
argument|n.|an input passed to a function or a coherent reason supporting a conclusion
arithmetic|n.|the branch of mathematics dealing with numbers and basic operations
array|n.|an indexed collection or ordered grid of elements
asymmetry|n.|lack of equality or equivalence between corresponding halves
asymptote|n.|a line that a curve approaches arbitrarily closely at infinity
atom|n.|the smallest constituent unit of ordinary matter retaining chemical identity
attenuation|n.|the gradual reduction in amplitude or intensity of a signal
attribute|n.|a quality, property, or metadata field assigned to an object
audit|n.|a systematic inspection or review of records, code, or accounts
axiom|n.|a foundational statement accepted without proof within a deductive system
axis|n.|a fixed reference line used for coordinate measurement or rotation
azimuth|n.|the horizontal clockwise angle measured from true north
balance|n.|an even distribution of weight, force, or financial totals
bandwidth|n.|the maximum data rate or frequency span a channel can carry
baseline|n.|a reference line or initial measurement used for comparison
beam|n.|a structural load-bearing member spanning between supports
benchmark|n.|a standardized test used to compare speed or efficiency
bezier|n.|a smooth parametric curve defined by control points
bijection|n.|a one-to-one and onto mapping between two sets
binary|adj.|composed of two parts or expressed in base-2 notation
binding|n.|a link connecting symbols, keys, or pages together
binomial|n.|an algebraic expression consisting of the sum or difference of two terms
biology|n.|the natural science studying living organisms and life processes
bisect|v.|to divide a line, angle, or figure into two equal parts
blueprint|n.|a detailed technical plan or architectural drawing
boolean|adj.|denoting a binary logical value of true or false
boundary|n.|a line or surface marking the outer limit of a region
bracket|n.|a mark or structural support enclosing or holding items
buffer|n.|a temporary region of memory holding data in transit or isolating signals
calibrate|v.|to determine accurate physical scale or measurement units against a known standard
calibration|n.|adjustment of an instrument or page scale to match known dimensions
callout|n.|an annotation box connected to a target via a leader arrow
canvas|n.|a primary drawing or working surface in a visual editor
capacitance|n.|the ability of a conductor system to store electric charge per volt
caption|n.|a brief label or explanation accompanying a figure or measurement
carbon|n.|a nonmetallic element forming the chemical backbone of organic life
catalyst|n.|a substance that increases reaction rate without being consumed
cathode|n.|the electrode where reduction occurs or conventional current leaves
causal|adj.|relating to or acting as a cause of an effect
cell|n.|the smallest functional structural unit of an organism or grid table
centroid|n.|the geometric center of mass of a two-dimensional or three-dimensional region
chord|n.|a straight segment connecting two points on a circle or curve; a group of musical tones
circuit|n.|a closed path allowing electric current or logic signals to flow
circumference|n.|the enclosing perimeter distance around a circle
citation|n.|a formal reference to a published work or source
clause|n.|a distinct grammatical unit or numbered legal provision
clef|n.|a musical symbol placed at the beginning of a stave indicating pitch
clone|v.|to make an exact duplicate of an object, repository, or page
coefficient|n.|a numerical constant multiplying a variable term
cohesion|n.|molecular attraction uniting identical particles; logical unity in writing
collate|v.|to collect, compare, and assemble pages in logical order
collision|n.|intersection of geometric bodies or hash values
column|n.|a vertical pillar or vertical subdivision of layout text or data
compile|v.|to translate source code into executable machine instructions
complement|n.|the set of elements not in a given subset; an angle completing 90 or 180 degrees
component|n.|a constituent part of a larger mechanical, electrical, or software system
composite|adj.|made up of distinct materials or layers combined together
compound|n.|a substance formed by chemical union of elements; v. combine exponentially
compress|v.|to reduce file size or physical volume while retaining content
compute|v.|to calculate or process mathematically
concave|adj.|curving inward like the interior of a sphere or bowl
concept|n.|an abstract idea or generalized mental model
conclusion|n.|a reasoned judgment reached after examining evidence
concurrent|adj.|operating or occurring simultaneously across threads or events
condense|v.|to express in fewer words or change from vapor to liquid
conductance|n.|ease with which electric current flows through a material
cone|n.|a three-dimensional solid tapering smoothly from a circular base to an apex
configuration|n.|specific arrangement of parts, parameters, or settings
congruent|adj.|identical in shape and size; equivalent modulo an integer
conjecture|n.|an unproved mathematical proposition supported by evidence
conjugate|adj.|paired in reciprocal or symmetric algebraic form
conjunction|n.|a logical AND operation or connecting grammatical word
connect|v.|to join two shapes, nodes, or network endpoints
constant|n.|a quantity whose value remains unchanged under given conditions
constraint|n.|a condition or limitation restricting allowed values or layout
context|n.|surrounding words, state, or environment shaping meaning
continuous|adj.|unbroken across a spatial or temporal interval
contour|n.|a curve connecting points of equal elevation or boundary outline
contrast|n.|difference in luminance or properties making items distinguishable
converge|v.|to approach a definite limit as a parameter increases
convex|adj.|curving outward so every interior segment lies completely inside the shape
coordinate|n.|each of the numbers used to locate a point in space
corollary|n.|a theorem that follows readily from a previously proved proposition
correlation|n.|statistical or structural relationship between two variables
cosine|n.|trigonometric ratio of the adjacent side to the hypotenuse of a right triangle
count|n.|a marker tallying discrete items on a blueprint or diagram
covalent|adj.|sharing electron pairs between bonded atoms
criteria|n.|plural of criterion; standards by which something is judged
critical|adj.|decisive, urgent, or situated at a phase transition point
crop|v.|to trim unwanted outer edges from an image or canvas region
cubic|adj.|having three dimensions or degree three polynomial terms
cumulative|adj.|increasing progressively by successive additions
current|n.|flow rate of electric charge; adj. presently active
curvature|n.|the rate at which a curve deviates from a straight line
curve|n.|a smoothly bending path without sharp breaks
cycle|n.|a sequence of events repeating in regular order
cylinder|n.|a solid bounded by two parallel circular bases and a curved side
damping|n.|dissipation of oscillatory energy so motion settles smoothly without ringing
data|n.|recorded facts, measurements, or binary information for analysis
datum|n.|a single piece of data or a geometric reference baseline
decimal|adj.|pertaining to base-10 number representation
decode|v.|to convert compressed or encoded data back into usable form
deduce|v.|to derive a conclusion logically from general principles
default|n.|a preset option used automatically when none is specified
definition|n.|an exact statement of the meaning of a term or mathematical entity
degree|n.|a unit of plane angle (1/360 circle), temperature, or polynomial exponent
delete|v.|to remove text, ink, or pages permanently or to trash
delta|n.|finite difference between two quantities
density|n.|mass per unit volume or concentration per unit area
derivative|n.|the instantaneous rate of change of a function with respect to a variable
determinant|n.|a scalar value computed from a square matrix indicating invertibility
diagram|n.|a simplified schematic drawing showing structure or relationships
diameter|n.|straight segment passing through the center connecting opposite points on a circle
differentiate|v.|to compute a derivative or distinguish distinct features
diffusion|n.|net movement of particles or heat from higher to lower concentration
digit|n.|a single numeral symbol 0..9 or finger
digital|adj.|represented using discrete binary values
dimension|n.|measurable spatial extent such as length, width, or depth
diode|n.|two-terminal electronic component conducting current primarily in one direction
discrete|adj.|individually separate and distinct rather than continuous
dispatch|v.|to route an event, job, or call to its appropriate handler
displacement|n.|vector change from initial to final position
distance|n.|scalar length along a path or straight segment between two points
distribute|v.|to spread over an area or factor across parentheses
divergence|n.|outward vector flux density or departure from a common path
domain|n.|set of valid inputs to a function or organized web address space
dot|n.|a small circular mark used in grids, stippling, or inner products
draft|v.|to prepare preliminary technical drawings or prose
draw|v.|to produce strokes, lines, or diagrams on a canvas
duration|n.|length of elapsed time between start and end events
dynamic|adj.|changing over time or driven by forces and feedback
echo|n.|reflected sound wave or repeated message
edge|n.|a line segment bounding a polygon or connecting graph vertices
edit|v.|to modify, refine, or correct text, annotations, or pages
efficiency|n.|ratio of useful work or output to total resource input
eigenvalue|n.|scalar factor by which a linear operator stretches an eigenvector
elastic|adj.|able to deform under stress and spring back to original form
electrode|n.|conductor through which electricity enters or leaves a medium
electron|n.|subatomic particle carrying a single negative elementary charge
element|n.|a reusable saved group, UI widget, or pure chemical species
elevation|n.|height above ground datum or vertical orthographic view
ellipse|n.|closed oval curve where sum of distances to two foci is constant
embed|v.|to store or enclose content directly inside a container document
empirical|adj.|based on observation or experiment rather than pure theory
encode|v.|to convert text, media, or data into a specific serialized format
encrypt|v.|to scramble information with a cryptographic key so only authorized holders can read it
energy|n.|capacity to perform work or transfer heat, measured in joules
engine|n.|core computational subsystem executing domain logic
engineering|n.|application of math and physical sciences to design structures and systems
entropy|n.|measure of disorder, thermal dispersal, or information uncertainty
envelope|n.|enclosing boundary or amplitude outline around a waveform
enzyme|n.|biological protein catalyst speeding specific biochemical reactions
equal|adj.|identical in quantity, degree, or mathematical value
equation|n.|mathematical statement asserting equality between two expressions
equilateral|adj.|having all sides of identical length
equilibrium|n.|state in which opposing forces or rates are balanced with zero net change
equivalent|adj.|equal in value, function, or logical truth
erase|v.|to remove ink strokes or markups using an eraser tool
ergonomic|adj.|designed for natural comfort and human operational efficiency
error|n.|difference between an observed value and the true value; software failure
estimate|v.|to form an approximate calculation or measurement
euclidean|adj.|relating to flat geometry obeying the parallel postulate
evaluate|v.|to compute the numeric value of an expression
evidence|n.|observations or data proving or supporting a claim
evolution|n.|gradual directional change across generations or versions
exact|adj.|strictly accurate with zero approximation error
excerpt|n.|a short extract selected from a document
exclude|v.|to omit or filter out specific items
execute|v.|to run a program instruction, task, or plan
expand|v.|to open up an algebraic expression, file, or collapsed outline
experiment|n.|controlled procedure carried out to test a hypothesis
exponent|n.|power to which a base number or expression is raised
export|v.|to convert and save documents to an external file format like PDF or PNG
expression|n.|a finite combination of symbols representing a value or formula
extend|v.|to lengthen page margins, lines, or capability beyond current bounds
extract|v.|to pull selected pages, text, or embedded assets out of an archive
factor|n.|a divisor of an integer or polynomial; a causal variable
feature|n.|a distinctive capability, geometric attribute, or measured input
fiber|n.|threadlike structural filament or lightweight coroutine thread
field|n.|physical quantity assigned to every point in space, or an algebraic structure
filter|v.|to selectively retain items matching specified rules
finite|adj.|having bounded size or countable duration
flatten|v.|to bake vector annotations directly into the underlying PDF page stream
fluid|n.|substance capable of flowing smoothly, such as a liquid or gas
flux|n.|rate of flow of energy, fluid, or field lines through a surface
focus|n.|central point of convergence; UI state directing keyboard input
folder|n.|named container organizing documents hierarchically
font|n.|complete set of typographic glyphs sharing design style and weight
force|n.|vector interaction altering an object's momentum
format|n.|structured file encoding or visual styling attributes of text
formula|n.|concise symbolic rule or chemical composition expression
fourier|n.|mathematical decomposition of signals into constituent frequencies
fraction|n.|numerical ratio representing parts of a whole numerator over denominator
frame|n.|rigid perimeter border, timing interval, or single display render pass
frequency|n.|number of cycles per unit time, measured in hertz
friction|n.|force opposing relative motion between contacting surfaces
function|n.|a relation mapping each input element to exactly one output element
fundamental|adj.|forming a necessary central core or base frequency
fuse|v.|to join distinct signals, meshes, or components into one
gain|n.|ratio of output amplitude or power to input
gamma|n.|third Greek letter; luminance encoding exponent
gap|n.|open interval separating consecutive pages, elements, or intervals
gauge|n.|instrument or standard unit measuring thickness or pressure
gaussian|adj.|exhibiting the symmetric bell-curve normal probability distribution
generate|v.|to synthesize code, outlines, or geometry algorithmically
geometry|n.|mathematical study of points, lines, angles, surfaces, and solids
gradient|n.|vector pointing in the direction of steepest ascent of a scalar field
graph|n.|visual plot of functions or structure of nodes connected by edges
gravity|n.|fundamental attractive interaction proportional to mass
grid|n.|regular network of intersecting horizontal, vertical, or hexagonal lines
group|n.|collection of annotations moved together; algebraic set with closed associative operation
harmonic|adj.|oscillating at integer multiples of a fundamental frequency
hash|n.|fixed-length digest deterministically mapping arbitrary data bytes
hatch|n.|parallel or crossed diagonal fill pattern drawn inside shapes
header|n.|metadata block at the top of a file or page
helix|n.|three-dimensional spiral curve winding at constant angle around a cylinder
hesitate|v.|to pause briefly before committing an action
hexagon|n.|six-sided polygon commonly used in isometric and organic grids
highlight|v.|to mark important text or ink with translucent color
histogram|n.|bar diagram representing frequency distribution across bins
horizon|n.|apparent line separating sky from earth; orthographic vanishing line
horizontal|adj.|parallel to the horizon or X-axis
hybrid|adj.|combining two distinct engines or architectural approaches
hyperlink|n.|interactive reference jumping to another page or external URL
hypothesis|n.|testable proposed explanation formulated prior to experimentation
identity|n.|element leaving another unchanged under an operation; user authentication profile
image|n.|two-dimensional raster bitmap picture
impedance|n.|effective total opposition of a circuit to alternating current
implement|v.|to write complete working software realization of a specification
import|v.|to load external files such as PDF, DOCX, or images into a notebook
impulse|n.|integral of force over a short time interval
index|n.|lookup structure accelerating full-text or library search
inertia|n.|resistance of a physical body to changes in velocity
infer|v.|to deduce logically or statistically from observations
infinite|adj.|without bound or finite limit
ink|n.|digital vector strokes capturing stylus position, pressure, and tilt
inline|adj.|embedded directly inside a flow of text or host caller
input|n.|data or pointer events supplied into a tool or function
insert|v.|to place new pages, text, or objects between existing items
inspect|v.|to examine code, geometry, or runtime values closely
integral|n.|continuous summation calculating area, volume, or accumulated change
integrity|n.|state of being whole, valid, and uncorrupted
intensity|n.|power carried per unit cross-sectional area or color brightness
interface|n.|shared boundary specifying communication between modules or user controls
interpolate|v.|to construct smooth intermediate values between discrete sample points
intersect|v.|to cross or share common points in space
interval|n.|contiguous span between lower and upper endpoints
inverse|n.|operation or mapping that undoes the effect of another
invert|v.|to reverse luminance or color polarity for dark-mode viewing
ion|n.|atom or molecule bearing a net electric charge
isometric|adj.|grid arranged with axes spaced equally at 60 degrees for 3D sketching
isotope|n.|atomic variant sharing proton count but differing in neutron number
iterate|v.|to repeat an operation across elements or successive refinements
joint|n.|hinge, solder junction, or meeting vertex between line segments
joule|n.|SI unit of work or energy equal to one newton-meter
justify|v.|to align text flush with both left and right margins
kernel|n.|core OS supervisor or convolution weight matrix
key|n.|cryptographic secret, lookup identifier, or musical tonal center
kinematics|n.|description of motion without reference to causative forces
kinetic|adj.|relating to motion and kinetic energy
label|n.|short identifying text attached to UI buttons or measurements
lamina|n.|thin flat sheet or layer
landscape|adj.|page orientation wider than it is tall
laser|n.|temporary pointing reticle highlighting canvas areas during presentation
lasso|n.|freehand or rectangular loop selecting ink strokes and shapes
latex|n.|mathematical typesetting markup language rendered into equations
latitude|n.|angular distance north or south of the equator
layer|n.|named visibility and lock group partitioning annotations (PDF OCG)
layout|n.|spatial arrangement of pages, paragraphs, or user interface panels
leader|n.|thin guide line connecting a caption or callout to its target point
lemma|n.|canonical base word form or auxiliary theorem used in a proof
lens|n.|curved optical element focusing or refracting light
linear|adj.|forming a straight line or satisfying additivity and homogeneity
link|n.|clickable pointer between pages, connectors, or URLs
lock|v.|to protect notebooks with encryption or prevent layer modification
logarithm|n.|inverse function of exponentiation solving b^y = x
logic|n.|formal principles of valid inference and boolean circuits
loop|n.|closed path or repeated control flow block
luminance|n.|perceived brightness intensity emitted or reflected by a surface
magnitude|n.|scalar size or length of a vector quantity
manifold|n.|topological space locally resembling flat Euclidean space
margin|n.|blank border strip separating page edges from content area
markdown|n.|lightweight plain-text formatting syntax
markup|n.|structured annotation such as highlight, underline, callout, or shape
mass|n.|measure of an object's inertia and gravitational attraction
matrix|n.|rectangular array of numbers or expressions arranged in rows and columns
mean|n.|arithmetic average obtained by dividing sum by count
measure|v.|to quantify length, perimeter, area, volume, or angle in real units
median|n.|middle value separating the upper and lower halves of sorted data
membrane|n.|thin flexible barrier selectively transmitting fluids or signals
memory|n.|working RAM storage or cached graphical resources
merge|v.|to combine multiple PDFs, branches, or layers into one coherent document
mesh|n.|triangulated collection of vertices and indices submitted to GPU shaders
metric|n.|distance function defining geometry or quantitative performance indicator
micro|adj.|one-millionth factor or small-scale detail
mirror|v.|to reflect geometry across an axis or duplicate display output
modal|n.|focused dialog sheet requiring user confirmation or dismissal
model|n.|abstract data structures and mathematical representation of a system
module|n.|self-contained source unit exposing a cohesive public API
momentum|n.|product of mass and velocity conserved in closed systems
monotone|adj.|consistently non-decreasing or non-increasing
morph|v.|to smoothly interpolate geometry or layout between two states
motion|n.|physics-driven spring and easing transitions across frames
mutual|adj.|shared reciprocally between two entities
native|adj.|compiled directly for host machine architecture using OS APIs
negate|v.|to reverse numerical sign or logical boolean truth
network|n.|interconnected nodes communicating across links
neuron|n.|excitable biological or artificial computational cell summing weighted inputs
node|n.|single junction, tree element, or vertex in a graph
noise|n.|random unwanted fluctuations obscuring a signal
nominal|adj.|named baseline value prior to tolerances or inflation
normal|adj.|perpendicular vector to a surface, or standard baseline condition
normalize|v.|to scale vectors to unit length or standardize formatting
notebook|n.|multi-page digital document containing ink, PDFs, text, and audio
null|adj.|absent value, zero vector, or empty pointer
number|n.|mathematical object representing count, magnitude, or position
object|n.|discrete encapsulated shape, image, text box, or data structure
oblique|adj.|slanted neither parallel nor perpendicular to a reference axis
occlusion|n.|hiding content under tape strips or foreground layers
octave|n.|musical interval doubling fundamental frequency
offset|n.|relative spatial displacement or byte distance from start
opacity|n.|fraction of light blocked rather than transmitted (alpha channel)
opaque|adj.|completely blocking background content from showing through
optimize|v.|to improve speed, memory efficiency, or PDF storage compactness
orbit|n.|curved gravitationally bound trajectory around a central mass
order|n.|sequence ranking, z-layer depth, or derivative count
origin|n.|zero-coordinate anchor (0, 0) from which distances are measured
orthogonal|adj.|mutually perpendicular with zero inner product
oscillate|v.|to swing back and forth rhythmically around a central point
outline|n.|nested bookmark hierarchy table of contents; exterior vector contour
output|n.|processed result emitted by a computation or device
overlay|v.|to place one page or layer visibly atop another
override|v.|to supersede a default setting or existing PDF text span
oxide|n.|chemical compound containing at least one oxygen atom
packet|n.|discrete stylus digitizer report carrying position, pressure, and tilt
page|n.|single canvas sheet inside a notebook or PDF
palette|n.|curated set of colors, pens, or brush presets
pan|v.|to scroll or translate the viewport smoothly across the canvas
panel|n.|docked or floating side drawer presenting tools, outlines, or layers
paper|n.|textured page surface formatted with templates such as grids or staves
parabola|n.|symmetric U-shaped conic section equidistant from focus and directrix
parallel|adj.|lines or processes proceeding side-by-side without intersecting
parameter|n.|configurable constant shaping behavior of a mathematical curve or tool
parity|n.|odd-or-even classification or feature equivalence across frontends
parse|v.|to analyze raw text or binary streams into structured syntax trees
particle|n.|localized discrete point mass or ink stamp
passive|adj.|operating without external active power or input amplification
path|n.|ordered sequence of line and curve segments forming a vector shape
pattern|n.|repeating visual arrangement such as dot grid, hatch, or regex match
peak|n.|local maximum point in a waveform or dataset
pencil|n.|graphite stamp-engine tool shading dynamically with tilt and paper grain
perimeter|n.|total boundary distance enclosing a polygon or curved shape
period|n.|duration required for one complete repeating cycle
perpendicular|adj.|intersecting at an exact 90-degree right angle
perspective|n.|projection making parallel receding lines converge toward vanishing points
phase|n.|fractional cycle position of a wave, or stage of an execution plan
photon|n.|elementary quantum packet of electromagnetic energy
physics|n.|natural science investigating matter, energy, spacetime, and motion
pi|n.|irrational constant (~3.14159) ratio of circle circumference to diameter
pixel|n.|smallest addressable picture element of a raster image
plane|n.|flat endless two-dimensional surface
plot|v.|to mark data points or curves on coordinate axes
point|n.|zero-dimensional location or typographic length (1/72 inch)
polar|adj.|coordinates specified by radius distance and angle
polygon|n.|closed planar figure bounded by three or more straight segments
polyline|n.|continuous open path composed of connected straight line segments
polynomial|n.|sum of powers of variables multiplied by constant coefficients
portrait|adj.|page orientation taller than it is wide
position|n.|spatial coordinates relative to page or screen origin
potential|n.|stored scalar field capacity per unit charge or mass
power|n.|rate of energy transfer per unit time, measured in watts
precision|n.|degree of exactness or repeatability in numerical measurements
prefix|n.|beginning characters of a word, namespace, or unit multiplier
pressure|n.|continuous force per unit area, or stylus tip force (0..1)
preview|n.|live miniature rendering shown before committing a change
primary|adj.|main top-level toolbar or first-order component
prime|n.|integer > 1 divisible only by 1 and itself
prism|n.|solid with congruent parallel bases and flat rectangular sides
probability|n.|numerical likelihood between 0 and 1 that an event occurs
probe|v.|to test or sample values incrementally
process|v.|to transform pixels, text, or audio streams into refined output
product|n.|result of multiplying quantities or finished software deliverable
profile|n.|stored preset of brush settings, performance traces, or user identity
project|v.|to map 3D coordinates onto a 2D plane; n. organized workspace
proportion|n.|equality ratio between two fractions or part-to-whole scale
protractor|n.|circular drafting tool used to measure and snap angles accurately
proxy|n.|lightweight stand-in standing for a heavy deferred resource
pulse|n.|brief transient burst of energy, pressure, or UI highlight
quadtree|n.|hierarchical 2D spatial tree accelerating hit testing and viewport culling
quantum|n.|smallest discrete unit of a physical property
query|n.|search pattern or database lookup request
queue|n.|ordered first-in-first-out line of background jobs
radial|adj.|arranged concentrically around a center like a pie menu
radian|n.|SI unit of plane angle where subtended arc equals circle radius (~57.3 deg)
radius|n.|distance from center of a circle or sphere to its outer rim
range|n.|span between minimum and maximum values
raster|n.|rectangular pixel grid image as opposed to resolution-independent vectors
rate|n.|change of one variable per unit of time
ratio|n.|quantitative comparison showing how many times one value contains another
ray|n.|half-line extending indefinitely in one direction from an origin
reaction|n.|chemical transformation or physical equal-and-opposite response
read|v.|to load data from files or streams without mutating state
real|adj.|lying along the continuous number line; non-imaginary
recalibrate|v.|to re-establish accurate page scale ratios against known length
record|v.|to capture synchronized microphone audio alongside canvas ink
rectangle|n.|four-sided polygon with four right angles
rectify|v.|to straighten or convert alternating signal to unidirectional flow
recurrence|n.|equation defining sequence elements recursively from predecessors
redact|v.|to permanently scrub confidential text or areas from a PDF page
reduce|v.|to shrink complexity, animation intensity, or fraction terms
reflection|n.|mirror symmetry transformation across a line or plane
refraction|n.|bending of light rays passing across indices of refraction (Liquid Glass)
regex|n.|regular expression formal pattern matching strings concisely
region|n.|bounded connected area or viewport partition
register|v.|to record an identifier, listener, or brush into a lookup table
regression|n.|statistical curve fitting or unintended return of a software bug
regular|adj.|having equal sides and equal interior angles; obeying systematic patterns
relativity|n.|physical theory unifying space, time, and gravity
relay|v.|to forward packets or requests reliably
release|v.|to publish a production build or let go of a pointer drag
render|v.|to draw vector shapes, ink, PDFs, or UI chrome onto screen pixels
reorder|v.|to drag or move pages or outline items into a new sequence
replace|v.|to substitute matched text substrings with new content
reply|n.|threaded comment responding to an annotation in the markup list
repo|n.|version-controlled source directory holding crates and assets
resample|v.|to reconstruct continuous spline samples at denser intervals
resize|v.|to scale bounding width and height interactively
resolve|v.|to find a concrete target address, conflict winner, or image asset
resonance|n.|amplified oscillation occurring when driving frequency matches natural frequency
response|n.|output reaction or UI interaction feedback struct
restore|v.|to recover trashed pages or files back to active folders
retina|n.|high-DPI dense pixel display crispness
revision|n.|incrementing snapshot counter tracking document edits
ribbon|n.|variable-width tapered mesh outline representing fountain or brush strokes
rigid|adj.|preserving all pairwise distances under motion (no shear/scale)
rotate|v.|to turn pages or selected objects around their center point
round|v.|to approximate a value or smooth sharp polygon corners
row|n.|horizontal sequence of table cells or side-by-side grid cards
rule|n.|straight horizontal paper line or systematic principle
ruler|n.|straightedge drafting tool constraining strokes along an angle
sample|n.|single timestamped digitizer measurement `(x, y, pressure, tilt)`
saturate|v.|to intensify color chroma or clamp arithmetic at bounds
scalar|n.|single real number possessing magnitude without direction
scale|n.|calibrated unit ratio mapping drawing millimetres to real-world length
scan|v.|to examine font directories, pixels, or text lines sequentially
scatter|v.|to disperse samples or stamps stochastically
schema|n.|formal structural layout describing JSON or database records
scope|n.|visibility range of an identifier, rule, or dependency target
scroll|v.|to pan canvas content smoothly vertically or horizontally
section|n.|distinct document subdivision or architectural cross-cut view
segment|n.|straight line connecting two consecutive points
select|v.|to highlight text spans or enclose objects via lasso/box
semantics|n.|intended operational meaning of symbols and code
sensor|n.|hardware transducer measuring stylus tilt, pressure, or sound
sepia|n.|warm amber-brown monochrome tone reducing harsh blue glare
sequence|n.|ordered list of items or choreographed animations
serialize|v.|to encode in-memory structs into portable JSON or binary bytes
session|n.|live in-memory editing state backing an open document
shadow|n.|darkened gradient simulating elevation height above canvas
shape|n.|geometric vector object such as arrow, cloud box, polygon, or ellipse
shear|n.|skew transformation slanting perpendicular axes
sheet|n.|single paper page or modal overlay sliding smoothly over workspace
shift|n.|uniform spatial translation or modifier key toggling axis lock
sidebar|n.|collapsible navigation panel showing page thumbnails or outlines
sigma|n.|Greek letter denoting summation or standard deviation
signal|n.|time-varying waveform encoding audio, packets, or state
signature|n.|reusable handwritten cursive, font-styled, or imported verification mark
simplify|v.|to decimate redundant collinear points along a stroke path (RDP)
sine|n.|trigonometric ratio of opposite side to hypotenuse in a right triangle
sketch|n.|informal freehand drawing exploring ideas visually
slice|n.|borrowed contiguous subarray view with zero heap allocation
slope|n.|steepness measure `(dy / dx)` of a line or curve
smooth|v.|to filter hand jitter using splines, weighted averages, or springs
snap|v.|to align pointer input magnetically onto nearby grid intersections or vertices
snapshot|n.|copied rectangular page image region or undo rollback state
solid|adj.|three-dimensional closed volume or un-dashed continuous line
solve|v.|to compute unknown variable values satisfying equations
sort|v.|to arrange items in ascending or descending key order
source|n.|originating asset, code file, or PDF document
space|n.|empty separation padding or multidimensional vector manifold
span|n.|contiguous sequence of characters or extracted PDF words with bounds
spatial|adj.|relating to 2D/3D coordinates and geometric adjacency
spectrum|n.|distribution of wavelengths or frequency components
speed|n.|scalar rate of travel per unit time
sphere|n.|locus of points equidistant from a central 3D point
spline|n.|piecewise polynomial curve interpolating control points smoothly
split|v.|to divide a stroke under an eraser or separate a multi-page PDF
spread|n.|two facing pages displayed side-by-side in reading view
spring|n.|second-order damped harmonic oscillator driving natural UI motion
square|n.|four equal sides at right angles; number multiplied by itself
squiggly|adj.|wavy sinusoidal underline marking review notes or spelling
stack|n.|last-in-first-out container or vertical arrangement of pages
stamp|n.|textured dab deposited along a pencil path, or reusable markup seal
standard|n.|agreed reference specification or classic paper template
static|adj.|unchanging across frames or resolved at compile time
status|n.|current readiness state shown cleanly in a compact pill
stencil|n.|reusable template mask guiding repeated drawing shapes
sticky|adj.|compact colored margin note pinned directly over page content
stitch|v.|to combine adjacent tiles or scanned segments seamlessly
strikeout|n.|horizontal line drawn across marked-out PDF text
stroke|n.|single pen-down-to-pen-up ink path made of samples
structure|n.|coherent arrangement of interdependent components
study|v.|to review flashcards, concealed tape strips, or textbook notes
style|n.|visual properties combining color, width, dash, hatch, and font
stylus|n.|pressure- and tilt-sensing digital pen input device
sub|n.|lowercase subscript notation or subordinate outline item
subset|n.|set whose members all belong to another containing set
sum|n.|total accumulated from adding terms together
super|adj.|superscript notation raised above baseline
surface|n.|two-dimensional outer boundary or glass digitizer hardware
swipe|n.|fast linear pointer gesture erasing or dismissing items
symbol|n.|concise glyph representing a mathematical operator, tool, or concept
symmetry|n.|invariance of a shape under reflection, rotation, or inversion
sync|v.|to reconcile local notebook revisions cleanly with cloud storage
syntax|n.|grammatical structure governing valid code or expressions
system|n.|organized ensemble of interacting hardware and software parts
tab|n.|top document switcher pill or guitar tablature staff line
table|n.|structured grid of rows and columns
tangent|n.|line touching a curve cleanly at a single instant matching direction
tape|n.|opaque removable study mask concealing answers for active recall
taper|n.|gradual narrowing of pen stroke thickness at start and end
target|n.|destination endpoint, compile artifact, or hovered shape handle
telemetry|n.|real-time stream of packet rate, pressure, and tilt metrics
template|n.|pre-ruled paper background geometry (Cornell, isometric, hex, stave)
tensor|n.|multilinear array generalizing scalars, vectors, and matrices
term|n.|individual summand in an equation or specialized vocabulary word
tessellate|v.|to cover a plane without gaps or subdivide curves into GPU triangles
text|n.|editable character sequence laid out in boxes, PDF spans, or flow docs
texture|n.|GPU-resident bitmap cached for fast composite rendering
theorem|n.|mathematical statement rigorously proved from axioms
thermal|adj.|relating to heat transfer or temperature gradients
threshold|n.|cutoff level distinguishing signal from background noise
thumbnail|n.|scaled miniature page preview used for quick navigation
tile|n.|square subdivision of a high-DPI canvas baked off-thread
tilt|n.|angle of the stylus barrel relative to glass normal
time|n.|continuous chronological axis ordered in milliseconds
tint|n.|subtle color wash modulating brightness and contrast
tolerance|n.|permissible variation band around a nominal dimension or match
toolbar|n.|primary floating strip housing drawing and document tools
top|n.|uppermost boundary edge or parent outline level
topology|n.|geometric properties preserved under continuous bending without tearing
torque|n.|rotational analog of force equal to lever arm cross force
trace|v.|to track call paths or convert bitmap ink cleanly to paths
track|v.|to follow pointer contacts or habit streaks across days
transform|v.|to translate, scale, and rotate objects mathematically
transient|adj.|short-lived temporary state fading cleanly after use
translate|v.|to shift coordinates by `(dx, dy)` without rotation or scaling
transparent|adj.|allowing underlying canvas content to remain visible through glass
trash|n.|soft-delete holding area permitting recovery prior to purge
tree|n.|acyclic hierarchical structure of parent and child nodes
triangle|n.|three-sided polygon whose interior angles sum to 180 degrees
trigger|v.|to initiate an event, timer, or state transition
trim|v.|to remove leading/trailing whitespace or clip outer canvas borders
tuple|n.|ordered finite grouping of typed values
typography|n.|art and technique of arranging typefaces for clarity and rhythm
undo|v.|to revert the most recent editing action using stored deltas
uniform|adj.|constant throughout across space, spacing, or size
unit|n.|standardized measurement quantity such as millimetre, inch, or radian
update|v.|to refresh cached textures, layouts, or remote cloud files
upload|v.|to transfer local documents to cloud storage or GPU buffers
utility|n.|shared helper routine simplifying common tasks
validate|v.|to check inputs, tokens, or schemas for correctness before acting
value|n.|numeric magnitude, color lightness, or concrete datum
variable|n.|named placeholder representing an unknown or varying quantity
vector|n.|quantity having magnitude and direction; resolution-independent path graphics
velocity|n.|vector rate of change of position over time
verify|v.|to prove correctness through automated unit tests or checksums
vertex|n.|corner point where polygon edges meet
vertical|adj.|oriented along the Y-axis perpendicular to the horizon
vibration|n.|rapid periodic oscillation about an equilibrium point
view|n.|current zoom, pan, layout, and color filter projection of a document
viewport|n.|visible rectangular screen window looking onto the document canvas
virtual|adj.|simulated, lazy-evaluated, or visible-only scrolling rows
voltage|n.|electric potential difference per unit charge between two points
volume|n.|three-dimensional capacity measured as calibrated area times depth
warp|v.|to distort coordinates nonlinearly across a grid
watermark|n.|faint text or image stamp layered above or below PDF page content
wave|n.|disturbance propagating energy through space or a medium
weight|n.|gravitational force on mass; typographic stroke thickness (Regular/Semibold)
whiteboard|n.|unbounded infinite grid canvas for freeform brainstorming
width|n.|horizontal extent or pen nib diameter in millimetres
window|n.|OS host viewport containing tabs and canvas chrome
word|n.|contiguous sequence of alphabetic characters separated by whitespace
work|n.|dot product of force and displacement; background CPU job
workspace|n.|named project folder container separating Personal and Work documents
write|v.|to serialize modified data safely to disk or storage
x|n.|horizontal Cartesian axis coordinate
y|n.|vertical Cartesian axis coordinate (increasing downward on screen)
yield|v.|to produce an output value or give control cleanly back
zero|n.|additive identity numeral `0` separating positive and negative
zoom|n.|magnification factor scaling page millimetres to screen pixels
";

fn lexicon() -> &'static Vec<DictEntry> {
    use std::sync::OnceLock;
    static LEX: OnceLock<Vec<DictEntry>> = OnceLock::new();
    LEX.get_or_init(|| {
        RAW_LEXICON
            .lines()
            .filter_map(|line| {
                let mut parts = line.splitn(3, '|');
                let headword = parts.next()?.trim();
                let pos = parts.next()?.trim();
                let definition = parts.next()?.trim();
                (!headword.is_empty()).then_some(DictEntry { headword, pos, definition })
            })
            .collect()
    })
}

fn exact_find(word: &str) -> Option<DictEntry> {
    let list = lexicon();
    list.binary_search_by(|e| e.headword.cmp(word)).ok().map(|i| list[i].clone())
}

/// Normalize inflections/plurals/conjugations to find the dictionary headword offline.
pub fn lookup(raw: &str) -> Option<DictEntry> {
    let w: String = raw
        .trim()
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_ascii_lowercase();
    if w.is_empty() {
        return None;
    }
    if let Some(hit) = exact_find(&w) {
        return Some(hit);
    }
    // Common English suffix lemmatization rules.
    let candidates = lemma_candidates(&w);
    for c in candidates {
        if let Some(hit) = exact_find(&c) {
            return Some(hit);
        }
    }
    None
}

fn lemma_candidates(w: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(stem) = w.strip_suffix("ies") {
        out.push(format!("{stem}y"));
    }
    if let Some(stem) = w.strip_suffix("es") {
        out.push(stem.to_string());
    }
    if let Some(stem) = w.strip_suffix('s') && stem.len() >= 2 {
        out.push(stem.to_string());
    }
    if let Some(stem) = w.strip_suffix("ied") {
        out.push(format!("{stem}y"));
        out.push(format!("{stem}ie"));
    }
    if let Some(stem) = w.strip_suffix("ed") && stem.len() >= 2 {
        out.push(stem.to_string());
        out.push(format!("{stem}e"));
        if stem.len() >= 2 && stem.as_bytes()[stem.len() - 1] == stem.as_bytes()[stem.len() - 2] {
            out.push(stem[..stem.len() - 1].to_string());
        }
    }
    if let Some(stem) = w.strip_suffix("ing") && stem.len() >= 3 {
        out.push(stem.to_string());
        out.push(format!("{stem}e"));
        if stem.len() >= 2 && stem.as_bytes()[stem.len() - 1] == stem.as_bytes()[stem.len() - 2] {
            out.push(stem[..stem.len() - 1].to_string());
        }
    }
    if let Some(stem) = w.strip_suffix("tion") {
        out.push(format!("{stem}te"));
    }
    if let Some(stem) = w.strip_suffix("ly") && stem.len() >= 3 {
        out.push(stem.to_string());
    }
    if let Some(stem) = w.strip_suffix("er") && stem.len() >= 3 {
        out.push(stem.to_string());
        out.push(format!("{stem}e"));
    }
    if let Some(stem) = w.strip_suffix("est") && stem.len() >= 3 {
        out.push(stem.to_string());
        out.push(format!("{stem}e"));
    }
    out
}

/// Prefix autocomplete suggestions sorted alphabetically.
pub fn suggest(prefix: &str, limit: usize) -> Vec<DictEntry> {
    let p = prefix.trim().to_ascii_lowercase();
    if p.is_empty() || limit == 0 {
        return Vec::new();
    }
    lexicon()
        .iter()
        .filter(|e| e.headword.starts_with(&p))
        .take(limit)
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexicon_is_sorted_and_looks_up_exact_and_inflected_words() {
        let list = lexicon();
        assert!(list.len() >= 450, "lexicon size={}", list.len());
        for w in list.windows(2) {
            assert!(w[0].headword < w[1].headword, "unsorted or duplicate dictionary entries: {} vs {}", w[0].headword, w[1].headword);
        }
        assert_eq!(lookup("ALGORITHM").unwrap().headword, "algorithm");
        assert_eq!(lookup("equations.").unwrap().headword, "equation");
        assert_eq!(lookup("calibrated").unwrap().headword, "calibrate");
        assert_eq!(lookup("annotating").unwrap().headword, "annotate");
        assert_eq!(lookup("matrices"), None);
        assert!(!suggest("cal", 5).is_empty());
    }
}
