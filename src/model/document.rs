use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::ink::{
    Aabb, PageHyperlink, PageImage, PdfTextOverride, RecognizedInkSpan, RgbaColor, StickyNote,
    Stroke, TapeStrip, TextBox, TextMarkup, VectorShape,
};

/// Three first-class document types supported by NoteSys.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum DocumentKind {
    #[default]
    Notebook,
    Whiteboard,
    TextDocument,
}

impl DocumentKind {
    pub fn label(self) -> &'static str {
        match self {
            DocumentKind::Notebook => "Notebook",
            DocumentKind::Whiteboard => "Whiteboard",
            DocumentKind::TextDocument => "Text Document",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PaperSize {
    GoodNotesStandard,
    A3,
    #[default]
    A4,
    A5,
    A6,
    A7,
    UsLetter,
    Tabloid,
    Custom,
    // Added later: old archives never contain these names, and every one is a plain size.
    A2,
    A8,
    B4,
    B5,
    B6,
    UsLegal,
    HalfLetter,
    JuniorLegal,
    Executive,
    IndexCard,
    Slide16x9,
    Slide4x3,
    Square,
    PhoneTall,
}

impl PaperSize {
    pub fn dimensions_mm(self) -> (f32, f32) {
        match self {
            PaperSize::GoodNotesStandard => (166.0, 215.0),
            PaperSize::A3 => (297.0, 420.0),
            PaperSize::A4 => (210.0, 297.0),
            PaperSize::A5 => (148.0, 210.0),
            PaperSize::A6 => (105.0, 148.0),
            PaperSize::A7 => (74.0, 105.0),
            PaperSize::UsLetter => (215.9, 279.4),
            PaperSize::Tabloid => (279.4, 431.8),
            PaperSize::Custom => (210.0, 297.0),
            PaperSize::A2 => (420.0, 594.0),
            PaperSize::A8 => (52.0, 74.0),
            PaperSize::B4 => (250.0, 353.0),
            PaperSize::B5 => (176.0, 250.0),
            PaperSize::B6 => (125.0, 176.0),
            PaperSize::UsLegal => (215.9, 355.6),
            PaperSize::HalfLetter => (139.7, 215.9),
            PaperSize::JuniorLegal => (127.0, 203.2),
            PaperSize::Executive => (184.2, 266.7),
            PaperSize::IndexCard => (76.2, 127.0),
            PaperSize::Slide16x9 => (254.0, 143.0),
            PaperSize::Slide4x3 => (254.0, 190.5),
            PaperSize::Square => (210.0, 210.0),
            PaperSize::PhoneTall => (90.0, 160.0),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PaperSize::GoodNotesStandard => "GoodNotes Standard",
            PaperSize::A3 => "A3 (297 x 420 mm)",
            PaperSize::A4 => "A4 (210 x 297 mm)",
            PaperSize::A5 => "A5 (148 x 210 mm)",
            PaperSize::A6 => "A6 (105 x 148 mm)",
            PaperSize::A7 => "A7 (74 x 105 mm)",
            PaperSize::UsLetter => "Letter (8.5 x 11 in)",
            PaperSize::Tabloid => "Tabloid (11 x 17 in)",
            PaperSize::Custom => "Custom",
            PaperSize::A2 => "A2 (420 x 594 mm)",
            PaperSize::A8 => "A8 (52 x 74 mm)",
            PaperSize::B4 => "B4 (250 x 353 mm)",
            PaperSize::B5 => "B5 (176 x 250 mm)",
            PaperSize::B6 => "B6 (125 x 176 mm)",
            PaperSize::UsLegal => "Legal (8.5 x 14 in)",
            PaperSize::HalfLetter => "Half Letter (5.5 x 8.5 in)",
            PaperSize::JuniorLegal => "Junior Legal (5 x 8 in)",
            PaperSize::Executive => "Executive (7.25 x 10.5 in)",
            PaperSize::IndexCard => "Index Card (3 x 5 in)",
            PaperSize::Slide16x9 => "Slide 16:9",
            PaperSize::Slide4x3 => "Slide 4:3",
            PaperSize::Square => "Square (210 x 210 mm)",
            PaperSize::PhoneTall => "Phone / Tall 9:16",
        }
    }

    pub const ALL: [PaperSize; 22] = [
        PaperSize::GoodNotesStandard,
        PaperSize::A2,
        PaperSize::A3,
        PaperSize::A4,
        PaperSize::A5,
        PaperSize::A6,
        PaperSize::A7,
        PaperSize::A8,
        PaperSize::B4,
        PaperSize::B5,
        PaperSize::B6,
        PaperSize::UsLetter,
        PaperSize::UsLegal,
        PaperSize::HalfLetter,
        PaperSize::JuniorLegal,
        PaperSize::Executive,
        PaperSize::Tabloid,
        PaperSize::IndexCard,
        PaperSize::Slide16x9,
        PaperSize::Slide4x3,
        PaperSize::Square,
        PaperSize::PhoneTall,
    ];
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaperTemplate {
    #[default]
    Blank,
    RuledNarrow,
    RuledWide,
    Grid,
    Dotted,
    Cornell,
    MusicStaff,
    WeeklyPlanner,
    // Added in NoteSys 1.0. Old archives never contain these, and unknown names are not written
    // by older versions, so the format stays compatible in both directions for existing templates.
    DottedFive,
    DottedSeven,
    Isometric,
    Hexagonal,
    LegalPad,
    TwoColumn,
    FlashcardGrid,
    DailyTimeBlock,
    MonthlyCalendar,
    HabitTracker,
    Kanban,
    Ledger,
    GrandStaff,
    GuitarTab,
    GuitarScore,
    Storyboard,
    SingleColumnMix,
    SingleColumn,
    ThreeColumn,
    Todos,
    MeetingAgenda,
    SwotAnalysis,
    ProductLaunchPlan,
    DailyActionItems,
    DailyPlanner,
    WeeklyPlannerMon,
    WeeklyPlannerSun,
    MonthlyPlannerSun,
    AllInOnePlanner,
    YearOverview,
    AdhdFocus,
    StudyPlanner,
    ExamPrep,
    DissertationPlanner,
    MealPlanner,
    GroceryList,
    BudgetPlanner,
    ExpenseTracker,
    BillTracker,
    WorkoutLog,
    TravelItinerary,
    BakingLog,
    MoodTracker,
    FoodDiary,
    SleepTracker,
    DreamJournal,
    GratitudeJournal,
    ReadingLog,
    GoalSetting,
    Fishbone,
    VennDiagram,
    SipocMap,
    MarketingFunnel,
    Retrospective,
    RoadmapTimeline,
    OkrBoard,
    EisenhowerMatrix,
    BusinessModelCanvas,
    MindMapStarter,
    FlowchartStarter,
    GanttChart,
    UserJourneyMap,
    CoordinatePlane,
    PolarGraph,
    NumberLine,
    HandwritingPractice,
    HanziGrid,
    GenkouYoushi,
    CalligraphySlant,
    RuledMedium,
    RuledMini,
    GreggRuled,
    PitmanRuled,
    EngineeringGrid,
    Graph1mm,
    Graph5mm,
    Graph10mm,
    GraphEighthIn,
    GraphQuarterIn,
    Dotted10mm,
    IsometricDotted,
    HexEighthIn,
    HexQuarterIn,
    HexHalfIn,
    HexOneIn,
}

impl PaperTemplate {
    pub fn label(self) -> &'static str {
        match self {
            PaperTemplate::Blank => "Blank",
            PaperTemplate::RuledNarrow => "Ruled Narrow",
            PaperTemplate::RuledWide => "Ruled Wide",
            PaperTemplate::Grid => "Squared Paper",
            PaperTemplate::Dotted => "Dotted Paper",
            PaperTemplate::DottedFive => "Dotted 5 mm",
            PaperTemplate::DottedSeven => "Dotted 7 mm",
            PaperTemplate::Isometric => "Isometric Grid",
            PaperTemplate::Hexagonal => "Hexagonal",
            PaperTemplate::LegalPad => "Legal",
            PaperTemplate::Cornell => "Cornell",
            PaperTemplate::TwoColumn => "Two-Column Lecture",
            PaperTemplate::SingleColumnMix => "Single Column Mix",
            PaperTemplate::SingleColumn => "Single Column",
            PaperTemplate::ThreeColumn => "Three Column",
            PaperTemplate::FlashcardGrid => "Flashcard Grid",
            PaperTemplate::DailyTimeBlock => "Daily Time-Blocking",
            PaperTemplate::WeeklyPlanner => "Weekly Spread",
            PaperTemplate::MonthlyCalendar => "Monthly Planner (Mon start)",
            PaperTemplate::HabitTracker => "Habit Tracker",
            PaperTemplate::Kanban => "Kanban Task Tracker",
            PaperTemplate::Todos => "Todos",
            PaperTemplate::MeetingAgenda => "Smart Meeting Agenda",
            PaperTemplate::SwotAnalysis => "SWOT Analysis Sheet",
            PaperTemplate::ProductLaunchPlan => "Product Launch Plan",
            PaperTemplate::DailyActionItems => "Daily Action Items",
            PaperTemplate::Ledger => "Accounting Ledger",
            PaperTemplate::MusicStaff => "Music Paper",
            PaperTemplate::GrandStaff => "Grand Staff",
            PaperTemplate::GuitarTab => "Guitar Tablature",
            PaperTemplate::GuitarScore => "Guitar Score",
            PaperTemplate::Storyboard => "Storyboard",
            PaperTemplate::DailyPlanner => "Daily Planner",
            PaperTemplate::WeeklyPlannerMon => "Weekly Planner (Mon start)",
            PaperTemplate::WeeklyPlannerSun => "Weekly Planner (Sun start)",
            PaperTemplate::MonthlyPlannerSun => "Monthly Planner (Sun start)",
            PaperTemplate::AllInOnePlanner => "All-in-One Planner",
            PaperTemplate::YearOverview => "Year at a Glance",
            PaperTemplate::AdhdFocus => "ADHD Daily Focus",
            PaperTemplate::StudyPlanner => "Study Planner",
            PaperTemplate::ExamPrep => "Exam Prep",
            PaperTemplate::DissertationPlanner => "Dissertation Milestones",
            PaperTemplate::MealPlanner => "Weekly Meal Planner",
            PaperTemplate::GroceryList => "Grocery List",
            PaperTemplate::BudgetPlanner => "Monthly Budget",
            PaperTemplate::ExpenseTracker => "Expense Tracker",
            PaperTemplate::BillTracker => "Bill Tracker",
            PaperTemplate::WorkoutLog => "Workout Log",
            PaperTemplate::TravelItinerary => "Travel Itinerary",
            PaperTemplate::BakingLog => "Baking Log",
            PaperTemplate::MoodTracker => "Mood Tracker",
            PaperTemplate::FoodDiary => "Food Diary",
            PaperTemplate::SleepTracker => "Sleep Tracker",
            PaperTemplate::DreamJournal => "Dream Journal",
            PaperTemplate::GratitudeJournal => "Gratitude Journal",
            PaperTemplate::ReadingLog => "Reading Log",
            PaperTemplate::GoalSetting => "Goal Setting",
            PaperTemplate::Fishbone => "Fishbone Diagram",
            PaperTemplate::VennDiagram => "Venn Diagram",
            PaperTemplate::SipocMap => "SIPOC Map",
            PaperTemplate::MarketingFunnel => "Marketing Funnel",
            PaperTemplate::Retrospective => "Retrospective Board",
            PaperTemplate::RoadmapTimeline => "Roadmap Timeline",
            PaperTemplate::OkrBoard => "OKR Board",
            PaperTemplate::EisenhowerMatrix => "Priority Matrix",
            PaperTemplate::BusinessModelCanvas => "Business Model Canvas",
            PaperTemplate::MindMapStarter => "Mind Map",
            PaperTemplate::FlowchartStarter => "Flowchart",
            PaperTemplate::GanttChart => "Gantt Chart",
            PaperTemplate::UserJourneyMap => "User Journey Map",
            PaperTemplate::CoordinatePlane => "Coordinate Plane",
            PaperTemplate::PolarGraph => "Polar Graph",
            PaperTemplate::NumberLine => "Number Lines",
            PaperTemplate::HandwritingPractice => "Handwriting Practice",
            PaperTemplate::HanziGrid => "Chinese Character Grid",
            PaperTemplate::GenkouYoushi => "Japanese Manuscript (Genkoyoshi)",
            PaperTemplate::CalligraphySlant => "Calligraphy Guides",
            PaperTemplate::RuledMedium => "Notebook (Medium 7 mm)",
            PaperTemplate::RuledMini => "Notebook (Mini 5 mm)",
            PaperTemplate::GreggRuled => "Gregg Shorthand Ruled",
            PaperTemplate::PitmanRuled => "Pitman Shorthand Ruled",
            PaperTemplate::EngineeringGrid => "Engineering Grid",
            PaperTemplate::Graph1mm => "Graph Paper (1 mm)",
            PaperTemplate::Graph5mm => "Graph Paper (5 mm / 0.5 cm)",
            PaperTemplate::Graph10mm => "Graph Paper (1 cm)",
            PaperTemplate::GraphEighthIn => "Graph Paper (1/8 in)",
            PaperTemplate::GraphQuarterIn => "Graph Paper (1/4 in)",
            PaperTemplate::Dotted10mm => "Dotted (1 cm)",
            PaperTemplate::IsometricDotted => "Isometric Dotted",
            PaperTemplate::HexEighthIn => "Hexagonal Grid (1/8 in)",
            PaperTemplate::HexQuarterIn => "Hexagonal Grid (1/4 in)",
            PaperTemplate::HexHalfIn => "Hexagonal Grid (1/2 in)",
            PaperTemplate::HexOneIn => "Hexagonal Grid (1 in)",
        }
    }

    pub fn category(self) -> super::templates::TemplateCategory {
        use super::templates::TemplateCategory as C;
        // The groups the Goodnotes template sheet shows: Essentials, Writing Papers, Planner, Music,
        // and "More templates" (the downloadable layouts).
        match self {
            PaperTemplate::Blank | PaperTemplate::Dotted | PaperTemplate::DottedFive | PaperTemplate::DottedSeven | PaperTemplate::Dotted10mm | PaperTemplate::Grid | PaperTemplate::Isometric | PaperTemplate::IsometricDotted | PaperTemplate::Hexagonal | PaperTemplate::HexEighthIn | PaperTemplate::HexQuarterIn | PaperTemplate::HexHalfIn | PaperTemplate::HexOneIn | PaperTemplate::RuledNarrow | PaperTemplate::RuledWide | PaperTemplate::RuledMedium | PaperTemplate::RuledMini => C::Essentials,
            PaperTemplate::LegalPad | PaperTemplate::Cornell | PaperTemplate::GreggRuled | PaperTemplate::PitmanRuled | PaperTemplate::SingleColumnMix | PaperTemplate::SingleColumn | PaperTemplate::TwoColumn | PaperTemplate::ThreeColumn | PaperTemplate::FlashcardGrid => C::WritingPapers,
            PaperTemplate::Todos | PaperTemplate::WeeklyPlanner | PaperTemplate::MonthlyCalendar | PaperTemplate::DailyTimeBlock | PaperTemplate::HabitTracker | PaperTemplate::Ledger => C::Planner,
            PaperTemplate::MusicStaff | PaperTemplate::GrandStaff | PaperTemplate::GuitarTab | PaperTemplate::GuitarScore => C::Music,
            PaperTemplate::DailyPlanner | PaperTemplate::WeeklyPlannerMon | PaperTemplate::WeeklyPlannerSun | PaperTemplate::MonthlyPlannerSun | PaperTemplate::AllInOnePlanner | PaperTemplate::YearOverview | PaperTemplate::AdhdFocus | PaperTemplate::StudyPlanner | PaperTemplate::ExamPrep | PaperTemplate::DissertationPlanner | PaperTemplate::MealPlanner | PaperTemplate::GroceryList | PaperTemplate::BudgetPlanner | PaperTemplate::ExpenseTracker | PaperTemplate::BillTracker | PaperTemplate::WorkoutLog | PaperTemplate::TravelItinerary | PaperTemplate::BakingLog => C::Planner,
            PaperTemplate::MoodTracker | PaperTemplate::FoodDiary | PaperTemplate::SleepTracker | PaperTemplate::DreamJournal | PaperTemplate::GratitudeJournal | PaperTemplate::ReadingLog | PaperTemplate::GoalSetting => C::Trackers,
            PaperTemplate::Fishbone | PaperTemplate::VennDiagram | PaperTemplate::SipocMap | PaperTemplate::MarketingFunnel | PaperTemplate::Retrospective | PaperTemplate::RoadmapTimeline | PaperTemplate::OkrBoard | PaperTemplate::EisenhowerMatrix | PaperTemplate::BusinessModelCanvas | PaperTemplate::MindMapStarter | PaperTemplate::FlowchartStarter | PaperTemplate::GanttChart | PaperTemplate::UserJourneyMap => C::Whiteboard,
            PaperTemplate::CoordinatePlane | PaperTemplate::PolarGraph | PaperTemplate::NumberLine | PaperTemplate::EngineeringGrid | PaperTemplate::Graph1mm | PaperTemplate::Graph5mm | PaperTemplate::Graph10mm | PaperTemplate::GraphEighthIn | PaperTemplate::GraphQuarterIn => C::Math,
            PaperTemplate::HandwritingPractice | PaperTemplate::HanziGrid | PaperTemplate::GenkouYoushi | PaperTemplate::CalligraphySlant => C::Languages,
            PaperTemplate::Kanban | PaperTemplate::MeetingAgenda | PaperTemplate::SwotAnalysis | PaperTemplate::ProductLaunchPlan | PaperTemplate::DailyActionItems | PaperTemplate::Storyboard => C::MoreTemplates,
        }
    }

    pub fn line_spacing_mm(self) -> f32 {
        match self {
            PaperTemplate::RuledNarrow | PaperTemplate::RuledMedium => 7.0,
            PaperTemplate::RuledMini => 5.0,
            PaperTemplate::RuledWide => 9.0,
            PaperTemplate::LegalPad => 8.7,
            PaperTemplate::GreggRuled => 8.5,
            PaperTemplate::PitmanRuled => 8.0,
            PaperTemplate::Grid | PaperTemplate::Graph5mm | PaperTemplate::EngineeringGrid => 5.0,
            PaperTemplate::Graph1mm => 1.0,
            PaperTemplate::Graph10mm | PaperTemplate::Dotted10mm => 10.0,
            PaperTemplate::GraphEighthIn | PaperTemplate::HexEighthIn => 3.175,
            PaperTemplate::GraphQuarterIn | PaperTemplate::HexQuarterIn => 6.35,
            PaperTemplate::HexHalfIn => 12.7,
            PaperTemplate::HexOneIn => 25.4,
            PaperTemplate::Dotted => 6.0,
            PaperTemplate::DottedFive => 5.0,
            PaperTemplate::DottedSeven => 7.0,
            PaperTemplate::Isometric | PaperTemplate::IsometricDotted => 6.0,
            PaperTemplate::Hexagonal => 7.0,
            PaperTemplate::Cornell | PaperTemplate::TwoColumn | PaperTemplate::SingleColumn | PaperTemplate::MeetingAgenda | PaperTemplate::SwotAnalysis => 8.0,
            PaperTemplate::SingleColumnMix | PaperTemplate::ThreeColumn => 7.5,
            PaperTemplate::Todos => 8.5,
            PaperTemplate::MusicStaff => 18.0,
            PaperTemplate::WeeklyPlanner => 10.0,
            _ => 8.0,
        }
    }

    /// One line describing the geometry, shown in the zoomed template preview.
    pub fn details(self) -> String {
        match self {
            PaperTemplate::Blank => "No ruling".to_owned(),
            PaperTemplate::RuledNarrow | PaperTemplate::RuledWide => format!("{:.0} mm line spacing, 28 mm margin rule", self.line_spacing_mm()),
            PaperTemplate::LegalPad => "8.7 mm rules, double margin line and header rule".to_owned(),
            PaperTemplate::Grid => "5 mm squares".to_owned(),
            PaperTemplate::Dotted => "6 mm dot grid".to_owned(),
            PaperTemplate::DottedFive => "5 mm dot grid".to_owned(),
            PaperTemplate::DottedSeven => "7 mm dot grid".to_owned(),
            PaperTemplate::Isometric => "6 mm triangular grid at 30, 90 and 150 degrees".to_owned(),
            PaperTemplate::Hexagonal => "7 mm hexagons for organic chemistry".to_owned(),
            PaperTemplate::Cornell => "Cue column, notes area and summary band".to_owned(),
            PaperTemplate::TwoColumn => "Two columns under a header, for terms and notes".to_owned(),
            PaperTemplate::SingleColumnMix => "Blank top sketch half above a ruled notes column".to_owned(),
            PaperTemplate::SingleColumn => "Full-width clean 8 mm rules with left and right margins".to_owned(),
            PaperTemplate::ThreeColumn => "Three equal ruled columns under a header band".to_owned(),
            PaperTemplate::FlashcardGrid => "Ten question and answer cards per page".to_owned(),
            PaperTemplate::DailyTimeBlock => "Hourly blocks from 06:00 with a priorities box".to_owned(),
            PaperTemplate::WeeklyPlanner => "Seven day rows with a label column".to_owned(),
            PaperTemplate::MonthlyCalendar => "Seven columns by six weeks".to_owned(),
            PaperTemplate::HabitTracker => "Twelve habits across 31 days".to_owned(),
            PaperTemplate::Kanban => "To do, doing and done columns".to_owned(),
            PaperTemplate::ProductLaunchPlan => "Goal band over four phase columns and a milestone checklist".to_owned(),
            PaperTemplate::DailyActionItems => "Date line, three priorities and a checkbox task list".to_owned(),
            PaperTemplate::Todos => "Checkboxes down a clean 8.5 mm ruled task sheet".to_owned(),
            PaperTemplate::MeetingAgenda => "Topics and notes columns under a meeting agenda header".to_owned(),
            PaperTemplate::SwotAnalysis => "Four Strengths, Weaknesses, Opportunities and Threats quadrants".to_owned(),
            PaperTemplate::Ledger => "Date, description, debit, credit and balance".to_owned(),
            PaperTemplate::MusicStaff => "Five-line staves, 2.2 mm line gap".to_owned(),
            PaperTemplate::GrandStaff => "Treble and bass staves joined by a brace line".to_owned(),
            PaperTemplate::GuitarTab => "Six-line tablature systems".to_owned(),
            PaperTemplate::GuitarScore => "A staff above its tablature, in pairs".to_owned(),
            PaperTemplate::Storyboard => "Six 16:9 frames with caption lines".to_owned(),
            PaperTemplate::DailyPlanner => "Schedule from 06:00, top three priorities, to-do list and notes".to_owned(),
            PaperTemplate::WeeklyPlannerMon => "Seven day boxes starting Monday, week goals".to_owned(),
            PaperTemplate::WeeklyPlannerSun => "Seven day boxes starting Sunday, week goals".to_owned(),
            PaperTemplate::MonthlyPlannerSun => "Month grid starting Sunday with a notes area".to_owned(),
            PaperTemplate::AllInOnePlanner => "Month, week, to-do and notes on one page".to_owned(),
            PaperTemplate::YearOverview => "Twelve mini month grids".to_owned(),
            PaperTemplate::AdhdFocus => "Brain dump, top three, time blocks, breaks and wins".to_owned(),
            PaperTemplate::StudyPlanner => "Subject, topic, due date and done columns".to_owned(),
            PaperTemplate::ExamPrep => "Topic checklist and a revision schedule".to_owned(),
            PaperTemplate::DissertationPlanner => "Chapter milestones with deadlines and a word-count tracker".to_owned(),
            PaperTemplate::MealPlanner => "Seven days of breakfast, lunch, dinner and snacks".to_owned(),
            PaperTemplate::GroceryList => "Two columns of checkboxes".to_owned(),
            PaperTemplate::BudgetPlanner => "Income, savings goals and budget versus actual".to_owned(),
            PaperTemplate::ExpenseTracker => "Date, category, description and amount".to_owned(),
            PaperTemplate::BillTracker => "Bill, due date, amount and paid".to_owned(),
            PaperTemplate::WorkoutLog => "Exercises with four sets each".to_owned(),
            PaperTemplate::TravelItinerary => "Day-by-day plan and a packing list".to_owned(),
            PaperTemplate::BakingLog => "Ingredients, steps, result and changes".to_owned(),
            PaperTemplate::MoodTracker => "Thirty-one days by five moods".to_owned(),
            PaperTemplate::FoodDiary => "Meals, times, feelings and a water counter".to_owned(),
            PaperTemplate::SleepTracker => "Thirty-one days across 24 hours".to_owned(),
            PaperTemplate::DreamJournal => "Date, mood, the dream and recurring symbols".to_owned(),
            PaperTemplate::GratitudeJournal => "Three gratitudes, a highlight and an affirmation".to_owned(),
            PaperTemplate::ReadingLog => "Title, author, pages, finish date and rating".to_owned(),
            PaperTemplate::GoalSetting => "Goal, why it matters, steps with deadlines".to_owned(),
            PaperTemplate::Fishbone => "Cause-and-effect spine with six ribs".to_owned(),
            PaperTemplate::VennDiagram => "Three overlapping circles".to_owned(),
            PaperTemplate::SipocMap => "Suppliers, inputs, process, outputs, customers".to_owned(),
            PaperTemplate::MarketingFunnel => "Five funnel stages from awareness to loyalty".to_owned(),
            PaperTemplate::Retrospective => "Start, stop, continue and kudos columns".to_owned(),
            PaperTemplate::RoadmapTimeline => "Quarters across five swim lanes".to_owned(),
            PaperTemplate::OkrBoard => "One objective with three key results".to_owned(),
            PaperTemplate::EisenhowerMatrix => "Urgent and important quadrants".to_owned(),
            PaperTemplate::BusinessModelCanvas => "The nine building blocks".to_owned(),
            PaperTemplate::MindMapStarter => "A central idea with six branches".to_owned(),
            PaperTemplate::FlowchartStarter => "Dot grid with a legend of flowchart shapes".to_owned(),
            PaperTemplate::GanttChart => "Tasks against twelve weeks".to_owned(),
            PaperTemplate::UserJourneyMap => "Five stages by doing, thinking, feeling, pain points, ideas".to_owned(),
            PaperTemplate::CoordinatePlane => "Labelled x and y axes on a 5 mm grid".to_owned(),
            PaperTemplate::PolarGraph => "Concentric circles with 30 degree rays".to_owned(),
            PaperTemplate::NumberLine => "Rows of ticked number lines".to_owned(),
            PaperTemplate::HandwritingPractice => "Three-line guides for letters".to_owned(),
            PaperTemplate::HanziGrid => "14 mm squares with cross and diagonal guides".to_owned(),
            PaperTemplate::GenkouYoushi => "Square manuscript grid".to_owned(),
            PaperTemplate::CalligraphySlant => "Slanted guides with ascender and descender lines".to_owned(),
            PaperTemplate::RuledMedium => "7 mm horizontal rules with margin line".to_owned(),
            PaperTemplate::RuledMini => "5 mm compact ruled paper with margin line".to_owned(),
            PaperTemplate::GreggRuled => "Two-column Gregg shorthand ruled sheet".to_owned(),
            PaperTemplate::PitmanRuled => "Three-column Pitman shorthand ruled sheet".to_owned(),
            PaperTemplate::EngineeringGrid => "5 mm bordered engineering pad with 25 mm major rules and header".to_owned(),
            PaperTemplate::Graph1mm => "1 mm fine graph grid with 10 mm major rules".to_owned(),
            PaperTemplate::Graph5mm => "5 mm framed graph grid with 25 mm major rules".to_owned(),
            PaperTemplate::Graph10mm => "10 mm (1 cm) graph paper".to_owned(),
            PaperTemplate::GraphEighthIn => "1/8 in graph grid with 1 in major lines".to_owned(),
            PaperTemplate::GraphQuarterIn => "1/4 in graph grid with 1 in major lines".to_owned(),
            PaperTemplate::Dotted10mm => "1 cm dot grid".to_owned(),
            PaperTemplate::IsometricDotted => "Triangular isometric dot lattice".to_owned(),
            PaperTemplate::HexEighthIn => "1/8 in hexagonal grid".to_owned(),
            PaperTemplate::HexQuarterIn => "1/4 in hexagonal grid".to_owned(),
            PaperTemplate::HexHalfIn => "1/2 in hexagonal grid".to_owned(),
            PaperTemplate::HexOneIn => "1 in hexagonal grid".to_owned(),
        }
    }

    pub const ALL: [PaperTemplate; 93] = [
        PaperTemplate::Blank,
        PaperTemplate::Dotted,
        PaperTemplate::DottedFive,
        PaperTemplate::DottedSeven,
        PaperTemplate::Grid,
        PaperTemplate::Isometric,
        PaperTemplate::Hexagonal,
        PaperTemplate::RuledNarrow,
        PaperTemplate::RuledWide,
        PaperTemplate::LegalPad,
        PaperTemplate::Cornell,
        PaperTemplate::SingleColumnMix,
        PaperTemplate::SingleColumn,
        PaperTemplate::TwoColumn,
        PaperTemplate::ThreeColumn,
        PaperTemplate::FlashcardGrid,
        PaperTemplate::DailyTimeBlock,
        PaperTemplate::WeeklyPlanner,
        PaperTemplate::MonthlyCalendar,
        PaperTemplate::HabitTracker,
        PaperTemplate::Kanban,
        PaperTemplate::Todos,
        PaperTemplate::MeetingAgenda,
        PaperTemplate::SwotAnalysis,
        PaperTemplate::ProductLaunchPlan,
        PaperTemplate::DailyActionItems,
        PaperTemplate::Ledger,
        PaperTemplate::MusicStaff,
        PaperTemplate::GrandStaff,
        PaperTemplate::GuitarTab,
        PaperTemplate::GuitarScore,
        PaperTemplate::Storyboard,
        PaperTemplate::DailyPlanner,
        PaperTemplate::WeeklyPlannerMon,
        PaperTemplate::WeeklyPlannerSun,
        PaperTemplate::MonthlyPlannerSun,
        PaperTemplate::AllInOnePlanner,
        PaperTemplate::YearOverview,
        PaperTemplate::AdhdFocus,
        PaperTemplate::StudyPlanner,
        PaperTemplate::ExamPrep,
        PaperTemplate::DissertationPlanner,
        PaperTemplate::MealPlanner,
        PaperTemplate::GroceryList,
        PaperTemplate::BudgetPlanner,
        PaperTemplate::ExpenseTracker,
        PaperTemplate::BillTracker,
        PaperTemplate::WorkoutLog,
        PaperTemplate::TravelItinerary,
        PaperTemplate::BakingLog,
        PaperTemplate::MoodTracker,
        PaperTemplate::FoodDiary,
        PaperTemplate::SleepTracker,
        PaperTemplate::DreamJournal,
        PaperTemplate::GratitudeJournal,
        PaperTemplate::ReadingLog,
        PaperTemplate::GoalSetting,
        PaperTemplate::Fishbone,
        PaperTemplate::VennDiagram,
        PaperTemplate::SipocMap,
        PaperTemplate::MarketingFunnel,
        PaperTemplate::Retrospective,
        PaperTemplate::RoadmapTimeline,
        PaperTemplate::OkrBoard,
        PaperTemplate::EisenhowerMatrix,
        PaperTemplate::BusinessModelCanvas,
        PaperTemplate::MindMapStarter,
        PaperTemplate::FlowchartStarter,
        PaperTemplate::GanttChart,
        PaperTemplate::UserJourneyMap,
        PaperTemplate::CoordinatePlane,
        PaperTemplate::PolarGraph,
        PaperTemplate::NumberLine,
        PaperTemplate::HandwritingPractice,
        PaperTemplate::HanziGrid,
        PaperTemplate::GenkouYoushi,
        PaperTemplate::CalligraphySlant,
        PaperTemplate::RuledMedium,
        PaperTemplate::RuledMini,
        PaperTemplate::GreggRuled,
        PaperTemplate::PitmanRuled,
        PaperTemplate::EngineeringGrid,
        PaperTemplate::Graph1mm,
        PaperTemplate::Graph5mm,
        PaperTemplate::Graph10mm,
        PaperTemplate::GraphEighthIn,
        PaperTemplate::GraphQuarterIn,
        PaperTemplate::Dotted10mm,
        PaperTemplate::IsometricDotted,
        PaperTemplate::HexEighthIn,
        PaperTemplate::HexQuarterIn,
        PaperTemplate::HexHalfIn,
        PaperTemplate::HexOneIn,
    ];
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PaperTheme {
    Custom { background: RgbaColor, foreground: RgbaColor },
    #[default]
    White,
    Cream,
    Dark,
}

impl PaperTheme {
    pub fn dark_paper(self) -> bool {
        let c = self.bg_color();
        u32::from(c.r) * 299 + u32::from(c.g) * 587 + u32::from(c.b) * 114 < 110_000
    }

    pub fn label(self) -> &'static str {
        match self {
            PaperTheme::Custom { .. } => "Custom",
            PaperTheme::White => "White",
            PaperTheme::Cream => "Cream",
            PaperTheme::Dark => "Dark",
        }
    }

    pub fn bg_color(self) -> RgbaColor {
        match self {
            PaperTheme::Custom { background, .. } => background,
            PaperTheme::White => RgbaColor::rgb(255, 255, 255),
            PaperTheme::Cream => RgbaColor::rgb(251, 247, 236),
            PaperTheme::Dark => RgbaColor::rgb(30, 32, 36),
        }
    }

    pub fn line_color(self) -> RgbaColor {
        match self {
            PaperTheme::Custom { foreground, .. } => foreground,
            PaperTheme::White => RgbaColor::rgb(214, 222, 232),
            PaperTheme::Cream => RgbaColor::rgb(218, 208, 188),
            PaperTheme::Dark => RgbaColor::rgb(64, 68, 78),
        }
    }

    pub fn margin_color(self) -> RgbaColor {
        match self {
            PaperTheme::Custom { foreground, .. } => foreground,
            PaperTheme::White => RgbaColor::rgb(235, 165, 165),
            PaperTheme::Cream => RgbaColor::rgb(220, 155, 145),
            PaperTheme::Dark => RgbaColor::rgb(130, 75, 80),
        }
    }

    pub const ALL: [PaperTheme; 3] = [PaperTheme::White, PaperTheme::Cream, PaperTheme::Dark];
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CoverStyle {
    Bright,
    Custom { background: RgbaColor, accent: RgbaColor },
    Kraft,
    #[default]
    Navy,
    Forest,
    Burgundy,
    Charcoal,
    Cream,
    SlateBlue,
    NoCover,
}

impl CoverStyle {
    pub fn label(self) -> &'static str {
        match self {
            CoverStyle::Bright => "Bright",
            CoverStyle::Custom { .. } => "Custom",
            CoverStyle::Kraft => "Kraft Paper",
            CoverStyle::Navy => "Deep Navy",
            CoverStyle::Forest => "Forest Green",
            CoverStyle::Burgundy => "Burgundy",
            CoverStyle::Charcoal => "Charcoal",
            CoverStyle::Cream => "Warm Cream",
            CoverStyle::SlateBlue => "Slate Blue",
            CoverStyle::NoCover => "No Cover",
        }
    }

    pub fn colors(self) -> (RgbaColor, RgbaColor) {
        // (primary cover, spine accent)
        match self {
            CoverStyle::Bright => (RgbaColor::rgb(0x53, 0xD5, 0xF7), RgbaColor::rgb(0x0D, 0x9B, 0xBF)),
            CoverStyle::Custom { background, accent } => (background, accent),
            CoverStyle::Kraft => (RgbaColor::rgb(0xB9, 0xA2, 0x7C), RgbaColor::rgb(0x8A, 0x76, 0x50)),
            CoverStyle::Navy => (RgbaColor::rgb(0x23, 0x3A, 0x66), RgbaColor::rgb(0x0F, 0x1F, 0x3D)),
            CoverStyle::Forest => (RgbaColor::rgb(0x2F, 0x6B, 0x4F), RgbaColor::rgb(0x17, 0x4A, 0x33)),
            CoverStyle::Burgundy => (RgbaColor::rgb(0x7A, 0x27, 0x35), RgbaColor::rgb(0x53, 0x18, 0x24)),
            CoverStyle::Charcoal => (RgbaColor::rgb(0x3A, 0x3D, 0x44), RgbaColor::rgb(0x20, 0x22, 0x27)),
            CoverStyle::Cream => (RgbaColor::rgb(0xF1, 0xE9, 0xD2), RgbaColor::rgb(0xD7, 0xC9, 0xA0)),
            CoverStyle::SlateBlue => (RgbaColor::rgb(0x5A, 0x6E, 0x91), RgbaColor::rgb(0x3A, 0x4B, 0x6B)),
            CoverStyle::NoCover => (RgbaColor::rgb(0xFA, 0xFA, 0xF6), RgbaColor::rgb(0xE2, 0xE2, 0xDA)),
        }
    }

    pub const ALL: [CoverStyle; 9] = [
        CoverStyle::Bright,
        CoverStyle::Kraft,
        CoverStyle::Navy,
        CoverStyle::Forest,
        CoverStyle::Burgundy,
        CoverStyle::Charcoal,
        CoverStyle::Cream,
        CoverStyle::SlateBlue,
        CoverStyle::NoCover,
    ];
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ScrollDirection {
    #[default]
    Vertical,
    Horizontal,
}

/// Interactive hyperlink embedded in an imported PDF page.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PdfLink {
    pub rect: Aabb,
    pub target_page_index: Option<usize>,
    pub external_uri: Option<String>,
}

/// Extracted text run from an imported PDF page (used for rendering fallback & instant search).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PdfTextSpan {
    /// Left end of the run and the top of its line, in millimetres on the page (y down).
    pub x_mm: f32,
    pub y_mm: f32,
    pub font_size_pt: f32,
    pub text: String,
    /// Width and height of the run, when its real position is known (0 for the old laid-out lines).
    #[serde(default)]
    pub width_mm: f32,
    #[serde(default)]
    pub height_mm: f32,
    /// Start of each character (and the end of the last) from `x_mm`; empty when unknown.
    #[serde(default)]
    pub offsets_mm: Vec<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageLayoutMode {
    #[default]
    #[serde(rename = "single_continuous", alias = "single")]
    Single,
    #[serde(rename = "two_page_continuous", alias = "two_page")]
    TwoPage,
    #[serde(rename = "cover_page_continuous", alias = "cover_page")]
    CoverPage,
}

impl PageLayoutMode {
    /// Group page indices into rows (each row has 1 or 2 page indices).
    #[cfg(test)]
    pub fn layout_rows(self, page_count: usize) -> Vec<Vec<usize>> {
        if page_count == 0 {
            return Vec::new();
        }
        match self {
            Self::Single => (0..page_count).map(|i| vec![i]).collect(),
            Self::TwoPage => (0..page_count).step_by(2).map(|i| if i + 1 < page_count { vec![i, i + 1] } else { vec![i] }).collect(),
            Self::CoverPage => {
                let mut rows = vec![vec![0]];
                let mut i = 1;
                while i < page_count {
                    if i + 1 < page_count {
                        rows.push(vec![i, i + 1]);
                    } else {
                        rows.push(vec![i]);
                    }
                    i += 2;
                }
                rows
            }
        }
    }

    /// Flat row pairs `(first_page, optional_second_page)` avoiding inner `Vec` allocations per row.
    pub fn layout_row_pairs(self, page_count: usize) -> Vec<(usize, Option<usize>)> {
        if page_count == 0 {
            return Vec::new();
        }
        match self {
            Self::Single => (0..page_count).map(|i| (i, None)).collect(),
            Self::TwoPage => (0..page_count)
                .step_by(2)
                .map(|i| (i, (i + 1 < page_count).then_some(i + 1)))
                .collect(),
            Self::CoverPage => {
                let mut rows = Vec::with_capacity(1 + page_count.saturating_sub(1).div_ceil(2));
                rows.push((0, None));
                let mut i = 1;
                while i < page_count {
                    rows.push((i, (i + 1 < page_count).then_some(i + 1)));
                    i += 2;
                }
                rows
            }
        }
    }
}

/// Nested PDF bookmark / Table of Contents entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutlineItem {
    pub title: String,
    pub page_index: usize,
    pub children: Vec<OutlineItem>,
}

/// Add a child entry to `parent_path` (or root if `None`).
pub fn add_outline_child(items: &mut Vec<OutlineItem>, parent_path: Option<&[usize]>, title: String, page_index: usize) -> bool {
    let item = OutlineItem { title, page_index, children: Vec::new() };
    match parent_path {
        None | Some([]) => {
            items.push(item);
            true
        }
        Some(path) => {
            if let Some(parent) = outline_mut_at(items, path) {
                parent.children.push(item);
                true
            } else {
                false
            }
        }
    }
}

pub fn outline_mut_at<'a>(items: &'a mut [OutlineItem], path: &[usize]) -> Option<&'a mut OutlineItem> {
    let (&idx, rest) = path.split_first()?;
    let item = items.get_mut(idx)?;
    if rest.is_empty() {
        Some(item)
    } else {
        outline_mut_at(&mut item.children, rest)
    }
}

pub fn rename_outline_at(items: &mut [OutlineItem], path: &[usize], new_title: &str) -> bool {
    let trimmed = new_title.trim();
    if trimmed.is_empty() {
        return false;
    }
    if let Some(item) = outline_mut_at(items, path) {
        item.title = trimmed.to_string();
        true
    } else {
        false
    }
}

pub fn remove_outline_at(items: &mut Vec<OutlineItem>, path: &[usize]) -> Option<OutlineItem> {
    let (&idx, rest) = path.split_first()?;
    if rest.is_empty() {
        (idx < items.len()).then(|| items.remove(idx))
    } else {
        let parent = items.get_mut(idx)?;
        remove_outline_at(&mut parent.children, rest)
    }
}

pub fn move_outline_at(items: &mut [OutlineItem], path: &[usize], delta: isize) -> bool {
    let (&idx, rest) = match path.split_first() {
        Some(p) => p,
        None => return false,
    };
    if !rest.is_empty() {
        return items.get_mut(idx).is_some_and(|p| move_outline_at(&mut p.children, rest, delta));
    }
    let target = idx as isize + delta;
    if target < 0 || (target as usize) >= items.len() || target as usize == idx {
        return false;
    }
    items.swap(idx, target as usize);
    true
}

/// Nest an outline item as the last child of its immediately preceding sibling.
pub fn indent_outline_at(items: &mut Vec<OutlineItem>, path: &[usize]) -> bool {
    let (&idx, rest) = match path.split_first() {
        Some(p) => p,
        None => return false,
    };
    if !rest.is_empty() {
        return items.get_mut(idx).is_some_and(|p| indent_outline_at(&mut p.children, rest));
    }
    if idx == 0 || idx >= items.len() {
        return false;
    }
    let child = items.remove(idx);
    items[idx - 1].children.push(child);
    true
}

/// Promote a nested child up one level immediately after its parent.
pub fn outdent_outline_at(items: &mut Vec<OutlineItem>, path: &[usize]) -> bool {
    if path.len() < 2 {
        return false;
    }
    if path.len() > 2 {
        return items.get_mut(path[0]).is_some_and(|p| outdent_outline_at(&mut p.children, &path[1..]));
    }
    let parent_idx = path[0];
    let child_idx = path[1];
    let Some(parent) = items.get_mut(parent_idx) else { return false };
    if child_idx >= parent.children.len() {
        return false;
    }
    let child = parent.children.remove(child_idx);
    items.insert(parent_idx + 1, child);
    true
}

#[cfg(test)]
pub fn flatten_outline_paths(items: &[OutlineItem]) -> Vec<(Vec<usize>, &OutlineItem)> {
    fn walk<'a>(items: &'a [OutlineItem], prefix: &mut Vec<usize>, out: &mut Vec<(Vec<usize>, &'a OutlineItem)>) {
        for (i, it) in items.iter().enumerate() {
            prefix.push(i);
            out.push((prefix.clone(), it));
            walk(&it.children, prefix, out);
            prefix.pop();
        }
    }
    let mut out = Vec::new();
    let mut prefix = Vec::new();
    walk(items, &mut prefix, &mut out);
    out
}

/// Metadata for an audio recording synced to handwritten strokes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AudioBookmark {
    pub id: Uuid,
    pub label: String,
    pub offset_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioClip {
    pub id: Uuid,
    pub asset_name: String,
    pub label: String,
    pub duration_ms: u64,
    pub created_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bookmarks: Vec<AudioBookmark>,
}

mod arc_vec_serde {
    use std::sync::Arc;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer, T: Serialize>(v: &Arc<Vec<T>>, s: S) -> Result<S::Ok, S::Error> {
        v.as_ref().serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Arc<Vec<T>>, D::Error> {
        Vec::<T>::deserialize(d).map(Arc::new)
    }
}

/// Watermark specification placed above or below page content.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WatermarkSpec {
    pub id: Uuid,
    pub text: Option<String>,
    pub image_asset: Option<String>,
    pub above_content: bool,
    pub rotation_deg: f32,
    pub opacity: f32,
    pub color: RgbaColor,
    pub font_size_pt: f32,
    pub scale: f32,
}

impl Default for WatermarkSpec {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            text: Some("CONFIDENTIAL".to_string()),
            image_asset: None,
            above_content: true,
            rotation_deg: -35.0,
            opacity: 0.28,
            color: RgbaColor::rgb(120, 128, 140),
            font_size_pt: 44.0,
            scale: 0.65,
        }
    }
}

/// Burned-in permanent area redaction rectangle in page-space millimeters.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RedactionBox {
    pub id: Uuid,
    pub rect_mm: [f32; 4],
    pub fill_color: RgbaColor,
    pub overlay_text: String,
    pub applied: bool,
}

impl Default for RedactionBox {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            rect_mm: [0.0, 0.0, 10.0, 10.0],
            fill_color: RgbaColor::rgb(16, 16, 18),
            overlay_text: String::new(),
            applied: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RichSpan {
    pub text: String,
    #[serde(default)] pub bold: bool,
    #[serde(default)] pub italic: bool,
    #[serde(default)] pub underline: bool,
    #[serde(default)] pub strike: bool,
    #[serde(default)] pub code: bool,
    #[serde(default)] pub highlight: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub link: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DatabaseViewKind { #[default] Table, Board, Gallery, Calendar, List, Timeline, Chart }

impl DatabaseViewKind {
    pub const ALL: [Self; 7] = [Self::Table, Self::Board, Self::Gallery, Self::Calendar, Self::List, Self::Timeline, Self::Chart];
    pub fn label(self) -> &'static str {
        match self { Self::Table => "Table", Self::Board => "Board", Self::Gallery => "Gallery", Self::Calendar => "Calendar", Self::List => "List", Self::Timeline => "Timeline", Self::Chart => "Chart" }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PropertyType { #[default] Text, Number, Select, MultiSelect, Date, Checkbox, Url, Email, Formula, Relation, Rollup }

impl PropertyType {
    pub const ALL: [Self; 11] = [Self::Text, Self::Number, Self::Select, Self::MultiSelect, Self::Date, Self::Checkbox, Self::Url, Self::Email, Self::Formula, Self::Relation, Self::Rollup];
    pub fn label(self) -> &'static str {
        match self { Self::Text => "Text", Self::Number => "Number", Self::Select => "Select", Self::MultiSelect => "Multi-select", Self::Date => "Date", Self::Checkbox => "Checkbox", Self::Url => "URL", Self::Email => "Email", Self::Formula => "Formula", Self::Relation => "Relation", Self::Rollup => "Rollup" }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RollupAgg { #[default] Count, Sum, Avg, Min, Max, PercentChecked }

impl RollupAgg {
    pub const ALL: [Self; 6] = [Self::Count, Self::Sum, Self::Avg, Self::Min, Self::Max, Self::PercentChecked];
    pub fn label(self) -> &'static str {
        match self { Self::Count => "Count", Self::Sum => "Sum", Self::Avg => "Average", Self::Min => "Min", Self::Max => "Max", Self::PercentChecked => "% Checked" }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PropertyDef {
    pub id: Uuid,
    pub name: String,
    pub kind: PropertyType,
    #[serde(default)] pub options: Vec<String>,
    #[serde(default)] pub formula: String,
    #[serde(default)] pub relation_target_db: Option<Uuid>,
    #[serde(default)] pub rollup_relation_prop: Option<Uuid>,
    #[serde(default)] pub rollup_target_prop: Option<Uuid>,
    #[serde(default)] pub rollup_agg: RollupAgg,
}

impl PropertyDef {
    pub fn new(name: impl Into<String>, kind: PropertyType) -> Self {
        Self { id: Uuid::new_v4(), name: name.into(), kind, options: Vec::new(), formula: String::new(), relation_target_db: None, rollup_relation_prop: None, rollup_target_prop: None, rollup_agg: RollupAgg::Count }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PropValue {
    #[serde(default)] pub text: String,
    #[serde(default)] pub number: f64,
    #[serde(default)] pub checked: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub multi: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub related_rows: Vec<Uuid>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DatabaseRow {
    pub id: Uuid,
    #[serde(default)] pub cells: std::collections::BTreeMap<Uuid, PropValue>,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub parent: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub dependencies: Vec<Uuid>,
}

impl DatabaseRow {
    pub fn new(cells: std::collections::BTreeMap<Uuid, PropValue>) -> Self {
        Self { id: Uuid::new_v4(), cells, body: String::new(), parent: None, dependencies: Vec::new() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterOp { Eq, Neq, Contains, Gt, Lt, IsChecked }

impl FilterOp {
    pub const ALL: [Self; 6] = [Self::Eq, Self::Neq, Self::Contains, Self::Gt, Self::Lt, Self::IsChecked];
    pub fn label(self) -> &'static str {
        match self { Self::Eq => "=", Self::Neq => "≠", Self::Contains => "contains", Self::Gt => ">", Self::Lt => "<", Self::IsChecked => "checked" }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FilterRule { pub prop_id: Uuid, pub op: FilterOp, pub value: String }

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FilterGroup {
    #[serde(default)] pub any: bool,
    #[serde(default)] pub rules: Vec<FilterRule>,
    #[serde(default)] pub children: Vec<Self>,
}

impl FilterGroup {
    fn matches(&self, rule: &impl Fn(&FilterRule) -> bool) -> bool {
        if self.rules.is_empty() && self.children.is_empty() { return true; }
        let mut results = self.rules.iter().map(rule).chain(self.children.iter().map(|group| group.matches(rule)));
        if self.any { results.any(|result| result) } else { results.all(|result| result) }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SortRule { pub prop_id: Uuid, pub ascending: bool }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedView {
    pub id: Uuid,
    pub name: String,
    pub kind: DatabaseViewKind,
    #[serde(default)] pub filters: Vec<FilterRule>,
    #[serde(default)] pub match_any_filter: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub filter_groups: Vec<FilterGroup>,
    #[serde(default)] pub sorts: Vec<SortRule>,
    #[serde(default)] pub group_by: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub chart_value: Option<Uuid>,
    #[serde(default)] pub date_prop: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub hidden_properties: Vec<Uuid>,
}

impl SavedView {
    pub fn new(name: impl Into<String>, kind: DatabaseViewKind) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            kind,
            filters: Vec::new(),
            match_any_filter: false,
            filter_groups: Vec::new(),
            sorts: Vec::new(),
            group_by: None,
            chart_value: None,
            date_prop: None,
            hidden_properties: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RowButtonAction {
    ToggleCheckbox(Uuid),
    AddFromTemplate(Uuid),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RowButton {
    pub label: String,
    pub action: RowButtonAction,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DatabaseSchema {
    pub id: Uuid,
    pub title: String,
    pub properties: Vec<PropertyDef>,
    pub rows: Vec<DatabaseRow>,
    pub views: Vec<SavedView>,
    #[serde(default)] pub active_view: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub row_templates: Vec<DatabaseRow>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub row_button: Option<RowButton>,
}

impl DatabaseSchema {
    pub fn sample(title: impl Into<String>) -> Self {
        let title_p = PropertyDef::new("Title", PropertyType::Text);
        let mut status_p = PropertyDef::new("Status", PropertyType::Select);
        status_p.options = vec!["Todo".into(), "In Progress".into(), "Done".into()];
        let score_p = PropertyDef::new("Score", PropertyType::Number);
        let mut bonus_p = PropertyDef::new("Weighted", PropertyType::Formula);
        bonus_p.formula = "round(prop(\"Score\") * 1.15)".into();
        let date_p = PropertyDef::new("Due", PropertyType::Date);
        let done_p = PropertyDef::new("Done", PropertyType::Checkbox);
        let (tp, sp, np, _bp, dp, cp) = (title_p.id, status_p.id, score_p.id, bonus_p.id, date_p.id, done_p.id);
        let mk_row = |name: &str, st: &str, sc: f64, dt: &str, ck: bool| {
            let mut cells = std::collections::BTreeMap::new();
            cells.insert(tp, PropValue { text: name.into(), ..Default::default() });
            cells.insert(sp, PropValue { text: st.into(), ..Default::default() });
            cells.insert(np, PropValue { number: sc, text: sc.to_string(), ..Default::default() });
            cells.insert(dp, PropValue { text: dt.into(), ..Default::default() });
            cells.insert(cp, PropValue { checked: ck, ..Default::default() });
            DatabaseRow::new(cells)
        };
        Self {
            id: Uuid::new_v4(),
            title: title.into(),
            properties: vec![title_p, status_p, score_p, bonus_p, date_p, done_p],
            rows: vec![
                mk_row("Spec Review", "Done", 95.0, "2026-11-28", true),
                mk_row("Workspace Sync", "In Progress", 80.0, "2026-11-29", false),
                mk_row("Release Checklist", "Todo", 70.0, "2026-12-01", false),
            ],
            views: vec![
                SavedView { id: Uuid::new_v4(), name: "All Rows".into(), kind: DatabaseViewKind::Table, filters: vec![], match_any_filter: false, filter_groups: Vec::new(), sorts: vec![], group_by: Some(sp), date_prop: Some(dp), chart_value: None, hidden_properties: Vec::new() },
                SavedView { id: Uuid::new_v4(), name: "Kanban".into(), kind: DatabaseViewKind::Board, filters: vec![], match_any_filter: false, filter_groups: Vec::new(), sorts: vec![], group_by: Some(sp), date_prop: Some(dp), chart_value: None, hidden_properties: Vec::new() },
                SavedView { id: Uuid::new_v4(), name: "Schedule".into(), kind: DatabaseViewKind::Calendar, filters: vec![], match_any_filter: false, filter_groups: Vec::new(), sorts: vec![], group_by: Some(sp), date_prop: Some(dp), chart_value: None, hidden_properties: Vec::new() },
            ],
            active_view: 0,
            row_templates: Vec::new(),
            row_button: None,
        }
    }

    pub fn display_cell(&self, all_dbs: &[DatabaseSchema], row_idx: usize, prop: &PropertyDef) -> String {
        let Some(row) = self.rows.get(row_idx) else { return String::new() };
        match prop.kind {
            PropertyType::Number => row.cells.get(&prop.id).map(|v| {
                if (v.number - v.number.round()).abs() < 1e-6 { format!("{}", v.number.round() as i64) } else { format!("{:.2}", v.number) }
            }).unwrap_or_default(),
            PropertyType::Checkbox => if row.cells.get(&prop.id).is_some_and(|v| v.checked) { "Yes".into() } else { "No".into() },
            PropertyType::MultiSelect => row.cells.get(&prop.id).map(|v| v.multi.join(", ")).unwrap_or_default(),
            PropertyType::Formula => self.eval_formula(&prop.formula, row),
            PropertyType::Rollup => self.eval_rollup(all_dbs, row, prop),
            PropertyType::Relation => {
                let n = row.cells.get(&prop.id).map(|v| v.related_rows.len()).unwrap_or(0);
                format!("{n} linked")
            }
            _ => row.cells.get(&prop.id).map(|v| v.text.clone()).unwrap_or_default(),
        }
    }

    pub fn eval_formula(&self, expr: &str, row: &DatabaseRow) -> String {
        self.formula_value(expr, row).map_or_else(|error| format!("Formula error: {error}"), |value| value.display())
    }

    pub fn formula_value(&self, expr: &str, row: &DatabaseRow) -> Result<crate::engine::formula::Value, String> {
        use crate::engine::formula::{Formula, Value};
        use std::cell::RefCell;
        use std::collections::HashMap;

        struct Evaluation<'a> {
            database: &'a DatabaseSchema,
            row: &'a DatabaseRow,
            formulas: RefCell<HashMap<Uuid, Option<Value>>>,
            error: RefCell<Option<String>>,
        }
        impl Evaluation<'_> {
            fn read(&self, name: &str, depth: u8) -> Option<Value> {
                if name == crate::engine::formula::ROW_ID_CONTEXT {
                    return Some(Value::Text(self.row.id.to_string()));
                }
                let property = self.database.properties.iter().find(|property| property.name.eq_ignore_ascii_case(name))?;
                if property.kind == PropertyType::Formula {
                    if depth >= 12 || self.formulas.borrow().get(&property.id).is_some_and(Option::is_none) {
                        *self.error.borrow_mut() = Some(format!("Circular or deeply nested property: {}", property.name));
                        return None;
                    }
                    if let Some(value) = self.formulas.borrow().get(&property.id) { return value.clone(); }
                    self.formulas.borrow_mut().insert(property.id, None);
                    let value = match Formula::parse(&property.formula).and_then(|formula| formula.evaluate(&|name| self.read(name, depth + 1))) {
                        Ok(value) => value,
                        Err(error) => {
                            *self.error.borrow_mut() = Some(format!("{}: {error}", property.name));
                            Value::Empty
                        }
                    };
                    self.formulas.borrow_mut().insert(property.id, Some(value.clone()));
                    return Some(value);
                }
                let cell = self.row.cells.get(&property.id)?;
                Some(match property.kind {
                    PropertyType::Number => Value::Number(cell.number),
                    PropertyType::Checkbox => Value::Bool(cell.checked),
                    PropertyType::MultiSelect => Value::List(cell.multi.iter().cloned().map(Value::Text).collect()),
                    PropertyType::Relation => Value::List(cell.related_rows.iter().map(|id| Value::Text(id.to_string())).collect()),
                    PropertyType::Date => Value::parse_date(&cell.text).unwrap_or_else(|| Value::Text(cell.text.clone())),
                    _ => Value::Text(cell.text.clone()),
                })
            }
        }
        if expr.trim().is_empty() { return Ok(Value::Empty); }
        let state = Evaluation { database: self, row, formulas: RefCell::default(), error: RefCell::default() };
        Formula::parse(expr).and_then(|formula| formula.evaluate(&|name| state.read(name, 0)))
            .and_then(|value| state.error.into_inner().map_or(Ok(value), Err))
    }

    pub fn eval_rollup(&self, all_dbs: &[DatabaseSchema], row: &DatabaseRow, prop: &PropertyDef) -> String {
        let Some(rel_id) = prop.rollup_relation_prop else { return "0".into() };
        let Some(rel_prop) = self.properties.iter().find(|p| p.id == rel_id) else { return "0".into() };
        let Some(target_db_id) = rel_prop.relation_target_db else { return "0".into() };
        let Some(target_db) = all_dbs.iter().find(|d| d.id == target_db_id) else { return "0".into() };
        let linked_ids = row.cells.get(&rel_id).map(|c| c.related_rows.as_slice()).unwrap_or(&[]);
        if matches!(prop.rollup_agg, RollupAgg::Count) {
            return linked_ids.len().to_string();
        }
        let Some(tprop_id) = prop.rollup_target_prop else { return linked_ids.len().to_string() };
        let target_rows: Vec<&DatabaseRow> = target_db.rows.iter().filter(|r| linked_ids.contains(&r.id)).collect();
        if target_rows.is_empty() { return "0".into(); }
        match prop.rollup_agg {
            RollupAgg::Count => target_rows.len().to_string(),
            RollupAgg::PercentChecked => {
                let ck = target_rows.iter().filter(|r| r.cells.get(&tprop_id).is_some_and(|c| c.checked)).count();
                format!("{}%", (ck * 100) / target_rows.len().max(1))
            }
            agg => {
                let nums: Vec<f64> = target_rows.iter().filter_map(|r| r.cells.get(&tprop_id).map(|c| c.number)).collect();
                if nums.is_empty() { return "0".into(); }
                let val = match agg {
                    RollupAgg::Sum => nums.iter().sum::<f64>(),
                    RollupAgg::Avg => nums.iter().sum::<f64>() / nums.len() as f64,
                    RollupAgg::Min => nums.iter().copied().fold(f64::INFINITY, f64::min),
                    RollupAgg::Max => nums.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                    _ => 0.0,
                };
                if (val - val.round()).abs() < 1e-6 { format!("{}", val.round() as i64) } else { format!("{val:.2}") }
            }
        }
    }

    pub fn filtered_sorted_row_indices(&self, all_dbs: &[DatabaseSchema], view_idx: usize) -> Vec<usize> {
        let Some(view) = self.views.get(view_idx) else { return (0..self.rows.len()).collect(); };
        let properties: std::collections::HashMap<_, _> = self.properties.iter().map(|property| (property.id, property)).collect();
        let mut out: Vec<usize> = (0..self.rows.len()).filter(|&ri| {
            let matches_rule = |rule: &FilterRule| {
                let Some(property) = properties.get(&rule.prop_id) else { return true; };
                let cell = self.rows[ri].cells.get(&property.id);
                let value = rule.value.trim();
                if rule.op == FilterOp::IsChecked {
                    return cell.is_some_and(|cell| cell.checked);
                }
                if matches!(rule.op, FilterOp::Gt | FilterOp::Lt) {
                    let actual = if property.kind == PropertyType::Number {
                        cell.map(|cell| cell.number)
                    } else {
                        self.display_cell(all_dbs, ri, property).parse().ok()
                    };
                    return actual.zip(value.parse::<f64>().ok()).is_some_and(|(actual, target)| {
                        if rule.op == FilterOp::Gt { actual > target } else { actual < target }
                    });
                }
                let display = self.display_cell(all_dbs, ri, property);
                match rule.op {
                    FilterOp::Eq => display.eq_ignore_ascii_case(value),
                    FilterOp::Neq => !display.eq_ignore_ascii_case(value),
                    FilterOp::Contains => display.to_lowercase().contains(&value.to_lowercase()),
                    _ => false,
                }
            };
            let mut results = view.filters.iter().map(matches_rule)
                .chain(view.filter_groups.iter().map(|group| group.matches(&matches_rule)));
            if view.match_any_filter && (!view.filters.is_empty() || !view.filter_groups.is_empty()) {
                results.any(|result| result)
            } else {
                results.all(|result| result)
            }
        }).collect();
        for sort in view.sorts.iter().rev() {
            if let Some(property) = properties.get(&sort.prop_id) {
                let keys: std::collections::HashMap<_, _> = out.iter().map(|&row| {
                    let value = self.display_cell(all_dbs, row, property);
                    (row, (value.parse::<f64>().ok().filter(|value| value.is_finite()), value.to_lowercase()))
                }).collect();
                out.sort_by(|a, b| {
                    let a = &keys[a];
                    let b = &keys[b];
                    let order = match (a.0, b.0) {
                        (Some(a), Some(b)) => a.total_cmp(&b),
                        (Some(_), None) => std::cmp::Ordering::Less,
                        (None, Some(_)) => std::cmp::Ordering::Greater,
                        _ => a.1.cmp(&b.1),
                    };
                    if sort.ascending { order } else { order.reverse() }
                });
            }
        }
        out
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlockKind { #[default] Paragraph, Heading, Task, Toggle, Callout, Columns, Table, InlineDatabase, Bullet, Code, Numbered, Quote, Divider, Equation, Bookmark, TableOfContents, Image, File, Audio, Pdf, Video, LinkToPage, Breadcrumb }

impl BlockKind {
    pub const ALL: [Self; 23] = [Self::Paragraph, Self::Heading, Self::Task, Self::Toggle, Self::Callout, Self::Columns, Self::Table, Self::InlineDatabase, Self::Bullet, Self::Code, Self::Numbered, Self::Quote, Self::Divider, Self::Equation, Self::Bookmark, Self::TableOfContents, Self::Image, Self::File, Self::Audio, Self::Pdf, Self::Video, Self::LinkToPage, Self::Breadcrumb];
    pub fn label(self) -> &'static str {
        match self { Self::Paragraph => "Paragraph", Self::Heading => "Heading", Self::Task => "Task",
            Self::Toggle => "Toggle", Self::Callout => "Callout", Self::Columns => "Columns", Self::Table => "Table", Self::InlineDatabase => "Inline Database", Self::Bullet => "Bullet", Self::Code => "Code",
            Self::Numbered => "Numbered list", Self::Quote => "Quote", Self::Divider => "Divider", Self::Equation => "Equation",
            Self::Bookmark => "Bookmark", Self::TableOfContents => "Table of contents",
            Self::Image => "Image", Self::File => "File attachment", Self::Audio => "Audio (WAV)", Self::Pdf => "PDF", Self::Video => "Video",
            Self::LinkToPage => "Link to page", Self::Breadcrumb => "Breadcrumb" }
    }
}

/// A view embedded in a different notebook from its source database.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LinkedDatabase {
    pub notebook_id: Uuid,
    pub database_id: Uuid,
    #[serde(default)] pub views: Vec<SavedView>,
    #[serde(default)] pub active_view: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageBlock {
    pub id: Uuid, pub kind: BlockKind, pub text: String,
    #[serde(default)] pub detail: String,
    #[serde(default)] pub checked: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub rows: Vec<Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub spans: Vec<RichSpan>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub sync_group_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub database_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub linked_database: Option<LinkedDatabase>,
}

impl PageBlock {
    pub fn new(kind: BlockKind) -> Self {
        let rows = if kind == BlockKind::Table { vec![vec![String::new(); 2]; 2] } else { Vec::new() };
        Self { id: Uuid::new_v4(), kind, text: String::new(), detail: String::new(), checked: false, rows, spans: Vec::new(), sync_group_id: None, database_id: None, linked_database: None }
    }
}

fn is_false(b: &bool) -> bool { !*b }
fn is_zero_u16(v: &u16) -> bool { *v == 0 }
fn arc_vec_is_empty<T>(v: &std::sync::Arc<Vec<T>>) -> bool { v.is_empty() }

/// Editable graphical Chemistry Molecule diagram placed directly on a canvas page (C022/G047).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChemAtomNode {
    pub symbol: String,
    /// Position in normalized local coordinates `(0.0..=1.0, 0.0..=1.0)` inside the object box.
    pub nx: f32,
    pub ny: f32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChemBondEdge {
    pub a: usize,
    pub b: usize,
    /// Bond order: 1 = single, 2 = double, 3 = triple.
    pub order: u8,
}

/// Editable graphical notation object rendered directly on a canvas page (C022/G047).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CanvasNotationKind {
    MusicStaff(crate::engine::notation::MusicStaff),
    ChemMolecule {
        title: String,
        atoms: Vec<ChemAtomNode>,
        bonds: Vec<ChemBondEdge>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanvasNotationObject {
    pub id: Uuid,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub kind: CanvasNotationKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer_id: Option<Uuid>,
}

/// Interactive Smart Paper Form Field placed on a page template (C023/G048).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SmartFieldKind {
    Checkbox { checked: bool },
    TextInput { value: String },
    DateField { iso_date: String },
    StudyTimer { target_secs: u32, elapsed_secs: u32, running: bool },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartPaperField {
    pub id: Uuid,
    pub label: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub kind: SmartFieldKind,
}

/// A single discrete page in a notebook or annotated PDF.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Page {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<PageBlock>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_page_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub collapsed: bool,
    pub id: Uuid,
    pub width_mm: f32,
    pub height_mm: f32,
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    pub rotation_deg: u16, // 0, 90, 180, 270
    pub template: PaperTemplate,
    pub theme: PaperTheme,
    #[serde(default, skip_serializing_if = "is_false")]
    pub bookmarked: bool,
    /// Optional 0-based page index into `assets/source.pdf`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf_page_index: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf_asset: Option<String>,
    /// Optional rendered background raster asset name inside `assets/`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_asset: Option<String>,
    #[serde(default, with = "arc_vec_serde", skip_serializing_if = "arc_vec_is_empty")]
    pub pdf_text_spans: std::sync::Arc<Vec<PdfTextSpan>>,
    #[serde(default, with = "arc_vec_serde", skip_serializing_if = "arc_vec_is_empty")]
    pub pdf_links: std::sync::Arc<Vec<PdfLink>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strokes: Vec<Stroke>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shapes: Vec<VectorShape>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub text_boxes: Vec<TextBox>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<PageImage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tape_strips: Vec<TapeStrip>,
    /// How the flowchart connectors on this page are glued to its shapes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub connector_links: Vec<super::connectors::ConnLink>,
    /// Answers Math Assist wrote on this page.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub math_results: Vec<super::ink::MathResult>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sticky_notes: Vec<StickyNote>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recognized_ink: Vec<RecognizedInkSpan>,
    /// Text found by OCR on pictures and scanned pages.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ocr_spans: Vec<super::ink::OcrSpan>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub text_markups: Vec<TextMarkup>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pdf_text_overrides: Vec<PdfTextOverride>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hyperlinks: Vec<PageHyperlink>,
    #[serde(default)]
    pub scale: crate::model::measurements::PageScale,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scale_viewports: Vec<crate::model::measurements::ScaleViewport>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub measurements: Vec<crate::model::measurements::Measurement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub margin_fill: Option<RgbaColor>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub watermarks: Vec<WatermarkSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub redactions: Vec<RedactionBox>,
    /// Graphical Music Staff & Chemistry Molecule objects rendered directly on the canvas (C022).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub canvas_notations: Vec<CanvasNotationObject>,
    /// Interactive Smart Paper form fields (checkboxes, text, date, study timer) on this page (C023).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub smart_fields: Vec<SmartPaperField>,
    #[serde(skip)]
    pub dirty_gen: u64,
    #[serde(skip)]
    pub ink_rev: u64,
    #[serde(skip)]
    pub shape_rev: u64,
}

impl Default for Page {
    fn default() -> Self {
        Self::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White)
    }
}

impl Page {
    #[inline]
    pub fn bump_dirty(&mut self) {
        self.dirty_gen = self.dirty_gen.wrapping_add(1);
    }

    #[inline]
    pub fn bump_ink(&mut self) {
        self.ink_rev = self.ink_rev.wrapping_add(1);
        self.dirty_gen = self.dirty_gen.wrapping_add(1);
    }

    #[inline]
    pub fn bump_shape(&mut self) {
        self.shape_rev = self.shape_rev.wrapping_add(1);
        self.dirty_gen = self.dirty_gen.wrapping_add(1);
    }

    /// O(1) structural signature for change detection (safe even under direct field mutation tests).
    pub fn quick_sig(&self) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        let mut mix = |v: u64| {
            h ^= v;
            h = h.wrapping_mul(0x100000001b3);
        };
        mix(self.width_mm.to_bits() as u64);
        mix(self.height_mm.to_bits() as u64);
        mix(self.rotation_deg as u64);
        mix(self.bookmarked as u64);
        {
            use std::hash::{Hash, Hasher};
            let mut dh = rustc_hash::FxHasher::default();
            std::mem::discriminant(&self.template).hash(&mut dh);
            std::mem::discriminant(&self.theme).hash(&mut dh);
            mix(dh.finish());
        }
        mix(self.dirty_gen);
        mix(self.ink_rev);
        mix(self.shape_rev);
        mix(self.strokes.len() as u64);
        if let Some(s) = self.strokes.first() {
            mix(s.id.as_u128() as u64);
            mix(std::sync::Arc::as_ptr(&s.samples) as u64);
            mix(u32::from_le_bytes([s.color.r, s.color.g, s.color.b, s.color.a]) as u64);
            mix(s.base_width_mm.to_bits() as u64);
        }
        if self.strokes.len() > 1 {
            if let Some(s) = self.strokes.last() {
                mix(s.id.as_u128() as u64);
                mix(std::sync::Arc::as_ptr(&s.samples) as u64);
                mix(u32::from_le_bytes([s.color.r, s.color.g, s.color.b, s.color.a]) as u64);
                mix(s.base_width_mm.to_bits() as u64);
            }
            if self.strokes.len() > 2 {
                let mid = &self.strokes[self.strokes.len() / 2];
                mix(mid.id.as_u128() as u64);
                mix(u32::from_le_bytes([mid.color.r, mid.color.g, mid.color.b, mid.color.a]) as u64);
            }
        }
        mix(self.shapes.len() as u64);
        if let Some(sh) = self.shapes.first() { mix(sh.id.as_u128() as u64); }
        if let Some(sh) = self.shapes.last() { mix(sh.id.as_u128() as u64); }
        mix(self.text_boxes.len() as u64);
        mix(self.images.len() as u64);
        mix(self.tape_strips.len() as u64);
        mix(self.connector_links.len() as u64);
        mix(self.math_results.len() as u64);
        mix(self.sticky_notes.len() as u64);
        mix(self.recognized_ink.len() as u64);
        mix(self.ocr_spans.len() as u64);
        for o in &self.ocr_spans { mix(o.text.len() as u64); }
        mix(self.text_markups.len() as u64);
        mix(self.pdf_text_overrides.len() as u64);
        mix(self.hyperlinks.len() as u64);
        mix(self.pdf_links.len() as u64);
        mix(self.pdf_text_spans.len() as u64);
        mix(self.measurements.len() as u64);
        mix(self.scale_viewports.len() as u64);
        mix(self.scale.real_units_per_mm.to_bits());
        mix(self.watermarks.len() as u64);
        mix(self.redactions.len() as u64);
        h
    }

    pub fn is_landscape(&self) -> bool {
        self.width_mm > self.height_mm
    }

    /// Turn the page on its side (width and height swap). Content is not moved.
    pub fn set_landscape(&mut self, landscape: bool) {
        if landscape != self.is_landscape() {
            std::mem::swap(&mut self.width_mm, &mut self.height_mm);
            self.bump_dirty();
        }
    }

    /// The named paper size this page matches (within 1 mm), or A4 for custom sizes.
    pub fn paper_size(&self) -> PaperSize {
        let (w, h) = (self.width_mm.min(self.height_mm), self.width_mm.max(self.height_mm));
        PaperSize::ALL
            .into_iter()
            .find(|s| {
                let (sw, sh) = s.dimensions_mm();
                (sw.min(sh) - w).abs() < 1.0 && (sw.max(sh) - h).abs() < 1.0
            })
            .unwrap_or(PaperSize::A4)
    }

    pub fn new(size: PaperSize, template: PaperTemplate, theme: PaperTheme) -> Self {
        let (w, h) = size.dimensions_mm();
        Self {
            id: Uuid::new_v4(),
            width_mm: w,
            height_mm: h,
            rotation_deg: 0,
            template,
            theme,
            bookmarked: false,
            pdf_page_index: None,
            pdf_asset: None,
            background_asset: None,
            pdf_text_spans: std::sync::Arc::new(Vec::new()),
            pdf_links: std::sync::Arc::new(Vec::new()),
            strokes: Vec::new(),
            shapes: Vec::new(),
            text_boxes: Vec::new(),
            images: Vec::new(),
            tape_strips: Vec::new(),
            connector_links: Vec::new(),
            math_results: Vec::new(),
            sticky_notes: Vec::new(),
            recognized_ink: Vec::new(),
            ocr_spans: Vec::new(),
            text_markups: Vec::new(),
            pdf_text_overrides: Vec::new(),
            hyperlinks: Vec::new(),
            scale: Default::default(),
            scale_viewports: Vec::new(),
            measurements: Vec::new(),
            margin_fill: None,
            watermarks: Vec::new(),
            redactions: Vec::new(),
            canvas_notations: Vec::new(),
            smart_fields: Vec::new(),
            blocks: Vec::new(),
            parent_page_id: None,
            collapsed: false,
            dirty_gen: 0,
            ink_rev: 0,
            shape_rev: 0,
        }
    }

    pub fn new_whiteboard(template: PaperTemplate, theme: PaperTheme) -> Self {
        Self {
            id: Uuid::new_v4(),
            width_mm: 2400.0,
            height_mm: 1600.0,
            rotation_deg: 0,
            template,
            theme,
            bookmarked: false,
            pdf_page_index: None,
            pdf_asset: None,
            background_asset: None,
            pdf_text_spans: std::sync::Arc::new(Vec::new()),
            pdf_links: std::sync::Arc::new(Vec::new()),
            strokes: Vec::new(),
            shapes: Vec::new(),
            text_boxes: Vec::new(),
            images: Vec::new(),
            tape_strips: Vec::new(),
            connector_links: Vec::new(),
            math_results: Vec::new(),
            sticky_notes: Vec::new(),
            recognized_ink: Vec::new(),
            ocr_spans: Vec::new(),
            text_markups: Vec::new(),
            pdf_text_overrides: Vec::new(),
            hyperlinks: Vec::new(),
            scale: Default::default(),
            scale_viewports: Vec::new(),
            measurements: Vec::new(),
            margin_fill: None,
            watermarks: Vec::new(),
            redactions: Vec::new(),
            canvas_notations: Vec::new(),
            smart_fields: Vec::new(),
            blocks: Vec::new(),
            parent_page_id: None,
            collapsed: false,
            dirty_gen: 0,
            ink_rev: 0,
            shape_rev: 0,
        }
    }

    pub fn effective_dimensions_mm(&self) -> (f32, f32) {
        if self.rotation_deg == 90 || self.rotation_deg == 270 {
            (self.height_mm, self.width_mm)
        } else {
            (self.width_mm, self.height_mm)
        }
    }

    /// A clockwise quarter turn of the whole page (see `model::pageops`).
    pub fn rotate_90(&mut self) {
        self.rotate_cw();
    }

    pub fn clear_annotations(&mut self) {
        self.strokes.clear();
        self.shapes.clear();
        self.text_boxes.clear();
        self.images.clear();
        self.tape_strips.clear();
        self.connector_links.clear();
        self.math_results.clear();
        self.sticky_notes.clear();
        self.recognized_ink.clear();
        self.ocr_spans.clear();
        self.text_markups.clear();
        self.pdf_text_overrides.clear();
        self.hyperlinks.clear();
        self.measurements.clear();
        self.bump_ink();
        self.bump_shape();
    }

    pub fn searchable_text(&self) -> String {
        let mut out = String::new();
        for block in &self.blocks {
            for value in [&block.text, &block.detail].into_iter().chain(block.rows.iter().flatten()) {
                out.push_str(value);
                out.push('\n');
            }
        }
        for tb in &self.text_boxes {
            out.push_str(&tb.text);
            out.push('\n');
        }
        for sn in &self.sticky_notes {
            out.push_str(&sn.text);
            out.push('\n');
        }
        for tm in &self.text_markups {
            if !tm.note.is_empty() {
                out.push_str(&tm.note);
                out.push('\n');
            }
        }
        for ov in &self.pdf_text_overrides {
            out.push_str(&ov.replacement_text);
            out.push('\n');
        }
        for rk in &self.recognized_ink {
            out.push_str(&rk.text);
            out.push('\n');
        }
        for span in self.pdf_text_spans.iter() {
            let trimmed = span.text.trim();
            if !trimmed.is_empty() {
                out.push_str(trimmed);
                out.push(' ');
            }
        }
        for span in &self.ocr_spans {
            let trimmed = span.text.trim();
            if trimmed.is_empty() {
                continue;
            }
            let cx = (span.bounds.min_x + span.bounds.max_x) * 0.5;
            let cy = (span.bounds.min_y + span.bounds.max_y) * 0.5;
            let covered_by_native = self.pdf_text_spans.iter().any(|nat| {
                let h = if nat.height_mm > 0.0 { nat.height_mm } else { (nat.font_size_pt * 0.38).max(2.5) };
                let w = if nat.width_mm > 0.0 { nat.width_mm } else { (nat.text.len() as f32 * nat.font_size_pt * 0.22).max(3.0) };
                cx >= nat.x_mm - 1.5 && cx <= nat.x_mm + w + 1.5 && cy >= nat.y_mm - 1.5 && cy <= nat.y_mm + h + 1.5
            });
            if !covered_by_native {
                out.push_str(trimmed);
                out.push('\n');
            }
        }
        for m in &self.measurements {
            if let Some(cap) = &m.custom_caption {
                out.push_str(cap);
                out.push('\n');
            }
        }
        out
    }
}

/// Keep outgoing link destinations stable while a page is in the bin.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeletedPage {
    pub index: usize,
    pub page: Page,
    pub link_targets: Vec<Option<Uuid>>,
}

/// Complete notebook, whiteboard, text document, or annotated PDF document.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Notebook {
    pub id: Uuid,
    pub title: String,
    #[serde(default)]
    pub kind: DocumentKind,
    #[serde(default = "default_workspace_name")]
    pub workspace: String,
    pub folder_id: Option<Uuid>,
    pub cover: CoverStyle,
    pub default_size: PaperSize,
    pub default_template: PaperTemplate,
    pub default_theme: PaperTheme,
    pub scroll_direction: ScrollDirection,
    #[serde(default)]
    pub layout_mode: PageLayoutMode,
    pub favorite: bool,
    pub trashed: bool,
    pub created_at: DateTime<Utc>,
    pub modified_at: DateTime<Utc>,
    pub tags: Vec<String>,
    pub is_pdf_document: bool,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub flow_text: String,
    /// Run-length encoded per-character styles for `flow_text`.
    #[serde(default)]
    pub flow_attrs: crate::engine::richtext::AttrRuns,
    #[serde(default)]
    pub flow_meta: crate::engine::richtext::FlowMeta,
    /// Page size, margins, columns, header and footer of a text document.
    #[serde(default)]
    pub page_setup: crate::engine::pagesetup::PageSetup,
    #[serde(default)]
    pub outline: Vec<OutlineItem>,
    #[serde(default)]
    pub audio_clips: Vec<AudioClip>,
    pub pages: Vec<Page>,
    #[serde(default)]
    pub deleted_pages: Vec<DeletedPage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<crate::model::layers::DocLayer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_layer_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_layer_id: Option<Uuid>,
    /// Optional BCP-47 language tag for this `.notesysnote` (e.g. `"de-CH"`, `"ja"`, `"ar"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub frontmatter: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub yaml_raw: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub databases: Vec<DatabaseSchema>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_cover: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "crate::engine::wordcraft::WordDocumentData::is_default")]
    pub word_data: crate::engine::wordcraft::WordDocumentData,
}

fn default_workspace_name() -> String {
    "Personal".into()
}

impl Default for Notebook {
    fn default() -> Self {
        Self::new("Untitled", None, CoverStyle::Navy, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White)
    }
}

impl Notebook {
    pub fn new(
        title: impl Into<String>,
        folder_id: Option<Uuid>,
        cover: CoverStyle,
        size: PaperSize,
        template: PaperTemplate,
        theme: PaperTheme,
    ) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4(),
            title: title.into(),
            kind: DocumentKind::Notebook,
            workspace: default_workspace_name(),
            folder_id,
            cover,
            default_size: size,
            default_template: template,
            default_theme: theme,
            scroll_direction: ScrollDirection::Vertical,
            layout_mode: PageLayoutMode::Single,
            favorite: false,
            trashed: false,
            created_at: now,
            modified_at: now,
            tags: Vec::new(),
            is_pdf_document: false,
            revision: 1,
            flow_text: String::new(),
            flow_attrs: Vec::new(),
            flow_meta: Default::default(),
            page_setup: Default::default(),
            outline: Vec::new(),
            audio_clips: Vec::new(),
            deleted_pages: Vec::new(),
            layers: Vec::new(),
            active_layer_id: None,
            focus_layer_id: None,
            language: None,
            frontmatter: std::collections::BTreeMap::new(),
            yaml_raw: String::new(),
            databases: Vec::new(),
            page_icon: None,
            page_cover: None,
            page_subtitle: None,
            word_data: crate::engine::wordcraft::WordDocumentData::default(),
            pages: vec![Page::new(size, template, theme)],
        }
    }

    pub fn new_whiteboard(title: impl Into<String>, folder_id: Option<Uuid>) -> Self {
        let mut nb = Self::new(
            title,
            folder_id,
            CoverStyle::SlateBlue,
            PaperSize::Custom,
            PaperTemplate::Dotted,
            PaperTheme::White,
        );
        nb.kind = DocumentKind::Whiteboard;
        nb.pages = vec![Page::new_whiteboard(PaperTemplate::Dotted, PaperTheme::White)];
        nb
    }

    pub fn new_text_document(title: impl Into<String>, folder_id: Option<Uuid>) -> Self {
        let mut nb = Self::new(
            title,
            folder_id,
            CoverStyle::Cream,
            PaperSize::A4,
            PaperTemplate::Blank,
            PaperTheme::White,
        );
        nb.kind = DocumentKind::TextDocument;
        {
            use crate::engine::richtext::*;
            let title = "Untitled Document";
            let body = "\n\nStart typing your notes here. Use the ribbon above for fonts, sizes, colours, lists and more.\n\n[ ] Try Bold with Ctrl+B\n[ ] Make a numbered list\n[ ] Export to Word (.rtf) from the Insert tab";
            nb.flow_text = format!("{title}{body}");
            let n = char_len(&nb.flow_text);
            let mut attrs = vec![CharStyle::default(); n];
            modify_range(&mut attrs, 0, char_len(title), |c| {
                c.size_pt = 28;
                c.flags = BOLD;
                c.color = rgb_u32([31, 78, 140]);
            });
            nb.flow_attrs = encode_runs(&attrs);
        }
        nb
    }

    pub fn quick_scratchpad(folder_id: Option<Uuid>) -> Self {
        Self::new(
            "Untitled Notebook",
            folder_id,
            CoverStyle::Kraft,
            PaperSize::A4,
            PaperTemplate::RuledNarrow,
            PaperTheme::White,
        )
    }

    /// Apply a page reordering to hyperlink and outline destinations.
    pub fn remap_destinations(&mut self, map: impl Fn(usize) -> Option<usize>) {
        for page in &mut self.pages {
            if !page.pdf_links.is_empty() {
                for link in std::sync::Arc::make_mut(&mut page.pdf_links) {
                    link.target_page_index = link.target_page_index.and_then(&map);
                }
            }
        }
        fn remap(items: &mut Vec<OutlineItem>, map: &impl Fn(usize)->Option<usize>) {
            let mut result = Vec::new();
            for mut item in std::mem::take(items) {
                remap(&mut item.children,map);
                if let Some(index) = map(item.page_index) {
                    item.page_index = index;
                    result.push(item);
                } else {
                    result.extend(item.children);
                }
            }
            *items = result;
        }
        remap(&mut self.outline,&map);
    }

    pub fn touch(&mut self) {
        self.modified_at = Utc::now();
        self.revision = self.revision.saturating_add(1);
    }
}

#[cfg(test)]
mod step2a_tests {
    use super::*;

    #[test]
    fn layout_rows_group_pages_per_mode() {
        assert_eq!(PageLayoutMode::Single.layout_rows(4), vec![vec![0], vec![1], vec![2], vec![3]]);
        assert_eq!(PageLayoutMode::TwoPage.layout_rows(5), vec![vec![0, 1], vec![2, 3], vec![4]]);
        assert_eq!(PageLayoutMode::CoverPage.layout_rows(4), vec![vec![0], vec![1, 2], vec![3]]);
        assert!(PageLayoutMode::CoverPage.layout_rows(0).is_empty());
    }

    #[test]
    fn nested_outline_crud_operations() {
        let mut items = Vec::new();
        assert!(add_outline_child(&mut items, None, "Ch 1".into(), 0));
        assert!(add_outline_child(&mut items, None, "Ch 2".into(), 4));
        assert!(add_outline_child(&mut items, Some(&[0]), "Sec 1.1".into(), 1));
        assert!(rename_outline_at(&mut items, &[0, 0], "Section 1.1"));
        assert_eq!(items[0].children[0].title, "Section 1.1");

        // Indent Ch 2 under Ch 1, then move it up before Section 1.1, then outdent back
        assert!(indent_outline_at(&mut items, &[1]));
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].children.len(), 2);
        assert!(move_outline_at(&mut items, &[0, 1], -1));
        assert_eq!(items[0].children[0].title, "Ch 2");
        assert!(outdent_outline_at(&mut items, &[0, 0]));
        assert_eq!(items.len(), 2);
        assert_eq!(items[1].title, "Ch 2");

        let flat = flatten_outline_paths(&items);
        assert_eq!(flat.len(), 3);
        let removed = remove_outline_at(&mut items, &[1]).unwrap();
        assert_eq!(removed.title, "Ch 2");
        assert_eq!(items.len(), 1);
    }

    #[test]
    fn page_searchable_text_includes_ocr_spans() {
        let mut page = Page::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        page.ocr_spans.push(super::super::ink::OcrSpan {
            text: "Scanned lecture theorem 7".into(),
            bounds: Aabb::from_rect(10.0, 10.0, 50.0, 8.0),
            confidence: 0.94,
        });
        assert!(page.searchable_text().contains("Scanned lecture theorem 7"));
    }
}
