class Photo < ApplicationRecord
  belongs_to :user
  has_many :comments, dependent: :destroy
  has_one :cover
  scope :recent, -> { order(created_at: :desc) }
  delegate :name, to: :user, prefix: true
  attribute :views, :integer, default: 0
  enum status: { draft: 0, live: 1 }

  def title
    "#{user_name}: #{id}"
  end
end
